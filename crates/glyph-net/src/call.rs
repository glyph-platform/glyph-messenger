//! Voice media over a dedicated iroh ALPN.
//!
//! Signaling (invite/accept/reject/hangup) stays on `glyph/dm/1`. After
//! accept, the caller dials `glyph/call/1` and both sides exchange 20 ms
//! frames of 16 kHz mono PCM16. NAT traversal is iroh's job.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use glyph_protocol::{CALL_ALPN, EndpointId};
use iroh::Endpoint;
use iroh::endpoint::{Connection, RecvStream, SendStream};
use iroh::protocol::{AcceptError, ProtocolHandler};
use tokio::sync::Mutex;
use tokio::time::interval;
use tracing::{debug, info, warn};

use crate::addr::{glyph_id, iroh_id};
use crate::error::{NetError, Result};
use crate::events::NetEvent;
use crate::framing::{read_frame, write_frame};

pub const SAMPLE_RATE: u32 = 16_000;
pub const FRAME_SAMPLES: usize = 320; // 20 ms

#[derive(Clone)]
pub struct CallProtocol {
    inner: Arc<CallInner>,
}

struct CallInner {
    endpoint: Endpoint,
    events: async_channel::Sender<NetEvent>,
    session: Mutex<Option<LiveCall>>,
    muted: Arc<AtomicBool>,
}

struct LiveCall {
    peer: EndpointId,
    stop: Arc<AtomicBool>,
}

impl std::fmt::Debug for CallProtocol {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallProtocol").finish_non_exhaustive()
    }
}

impl CallProtocol {
    pub fn new(endpoint: Endpoint, events: async_channel::Sender<NetEvent>) -> Self {
        Self {
            inner: Arc::new(CallInner {
                endpoint,
                events,
                session: Mutex::new(None),
                muted: Arc::new(AtomicBool::new(false)),
            }),
        }
    }

    pub async fn set_muted(&self, muted: bool) {
        self.inner.muted.store(muted, Ordering::Relaxed);
    }

    pub async fn hangup(&self) {
        if let Some(live) = self.inner.session.lock().await.take() {
            live.stop.store(true, Ordering::Relaxed);
        }
    }

    /// Caller side: dial the callee after they accepted.
    pub async fn dial(&self, peer: EndpointId) -> Result<()> {
        let addr = iroh::EndpointAddr::new(iroh_id(peer)?);
        info!(%peer, "dialing call media");
        let conn = self
            .inner
            .endpoint
            .connect(addr, CALL_ALPN)
            .await
            .map_err(|e| NetError::Connect(e.to_string()))?;
        let (send, recv) = conn.open_bi().await.map_err(|e| NetError::Connect(e.to_string()))?;
        self.spawn_media(peer, conn, send, recv).await
    }

    async fn spawn_media(
        &self,
        peer: EndpointId,
        conn: Connection,
        send: SendStream,
        recv: RecvStream,
    ) -> Result<()> {
        {
            let mut slot = self.inner.session.lock().await;
            if let Some(existing) = slot.take() {
                existing.stop.store(true, Ordering::Relaxed);
            }
            *slot = Some(LiveCall { peer, stop: Arc::new(AtomicBool::new(false)) });
        }
        let stop = self.inner.session.lock().await.as_ref().map(|s| s.stop.clone()).unwrap();
        let muted = self.inner.muted.clone();
        muted.store(false, Ordering::Relaxed);
        let events = self.inner.events.clone();
        let session = self.inner.clone();

        tokio::spawn(async move {
            let _ = events.send(NetEvent::CallConnected { peer }).await;
            if let Err(err) = pump_media(send, recv, stop.clone(), muted).await {
                debug!(%peer, %err, "call media ended");
            }
            stop.store(true, Ordering::Relaxed);
            let mut slot = session.session.lock().await;
            if slot.as_ref().map(|s| s.peer) == Some(peer) {
                *slot = None;
            }
            conn.close(0u32.into(), b"hangup");
            let _ = events.send(NetEvent::CallEnded { peer }).await;
        });
        Ok(())
    }
}

impl ProtocolHandler for CallProtocol {
    async fn accept(&self, connection: Connection) -> std::result::Result<(), AcceptError> {
        let peer = glyph_id(connection.remote_id());
        info!(%peer, "accepted call media");
        let (send, recv) = connection.accept_bi().await?;
        self.spawn_media(peer, connection, send, recv)
            .await
            .map_err(|e| AcceptError::from(std::io::Error::other(e.to_string())))?;
        Ok(())
    }
}

async fn pump_media(
    mut send: SendStream,
    mut recv: RecvStream,
    stop: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
) -> Result<()> {
    let (capture_rx, playback_tx, _audio) = spawn_audio(stop.clone(), muted);
    let mut ticker = interval(Duration::from_millis(20));
    let mut seq = 0u32;
    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        tokio::select! {
            _ = ticker.tick() => {
                let pcm = match capture_rx.try_recv() {
                    Ok(frame) => frame,
                    Err(_) => vec![0i16; FRAME_SAMPLES],
                };
                let mut packet = Vec::with_capacity(4 + pcm.len() * 2);
                packet.extend_from_slice(&seq.to_le_bytes());
                for s in pcm {
                    packet.extend_from_slice(&s.to_le_bytes());
                }
                seq = seq.wrapping_add(1);
                if let Err(err) = write_frame(&mut send, &packet).await {
                    debug!(%err, "call send");
                    break;
                }
            }
            frame = read_frame(&mut recv) => {
                match frame {
                    Ok(bytes) => {
                        if bytes.len() >= 4 {
                            let mut pcm = Vec::with_capacity((bytes.len() - 4) / 2);
                            let mut i = 4;
                            while i + 1 < bytes.len() {
                                pcm.push(i16::from_le_bytes([bytes[i], bytes[i + 1]]));
                                i += 2;
                            }
                            let _ = playback_tx.send(pcm);
                        }
                    }
                    Err(_) => break,
                }
            }
        }
    }
    stop.store(true, Ordering::Relaxed);
    Ok(())
}

struct AudioGuard {
    stop: Arc<AtomicBool>,
}

impl Drop for AudioGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn spawn_audio(
    stop: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
) -> (std::sync::mpsc::Receiver<Vec<i16>>, std::sync::mpsc::SyncSender<Vec<i16>>, AudioGuard) {
    let (cap_tx, cap_rx) = std::sync::mpsc::sync_channel::<Vec<i16>>(8);
    let (play_tx, play_rx) = std::sync::mpsc::sync_channel::<Vec<i16>>(8);
    let stop_thread = stop.clone();

    std::thread::Builder::new()
        .name("glyph-audio".into())
        .spawn(move || {
            if let Err(err) = run_cpal(stop_thread.clone(), muted, cap_tx, play_rx) {
                warn!(%err, "audio devices unavailable, call is silent");
                while !stop_thread.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        })
        .ok();

    (cap_rx, play_tx, AudioGuard { stop })
}

fn run_cpal(
    stop: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    cap_tx: std::sync::mpsc::SyncSender<Vec<i16>>,
    play_rx: std::sync::mpsc::Receiver<Vec<i16>>,
) -> Result<()> {
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    let host = cpal::default_host();
    let input =
        host.default_input_device().ok_or_else(|| NetError::Other("no input device".into()))?;
    let output =
        host.default_output_device().ok_or_else(|| NetError::Other("no output device".into()))?;

    let in_cfg = input.default_input_config().map_err(|e| NetError::Other(e.to_string()))?;
    let out_cfg = output.default_output_config().map_err(|e| NetError::Other(e.to_string()))?;

    let in_rate = in_cfg.sample_rate().0;
    let in_ch = in_cfg.channels();
    let out_rate = out_cfg.sample_rate().0;
    let out_ch = out_cfg.channels();

    let mut in_acc: Vec<i16> = Vec::new();
    let stop_in = stop.clone();
    let muted_in = muted.clone();
    let stream_in = input
        .build_input_stream(
            &in_cfg.into(),
            move |data: &[f32], _| {
                if stop_in.load(Ordering::Relaxed) {
                    return;
                }
                if muted_in.load(Ordering::Relaxed) {
                    return;
                }
                let mono = downsample_mono(data, in_ch, in_rate, SAMPLE_RATE);
                in_acc.extend_from_slice(&mono);
                while in_acc.len() >= FRAME_SAMPLES {
                    let frame: Vec<i16> = in_acc.drain(..FRAME_SAMPLES).collect();
                    let _ = cap_tx.try_send(frame);
                }
            },
            |err| warn!(%err, "input stream"),
            None,
        )
        .map_err(|e| NetError::Other(e.to_string()))?;

    let mut leftover: Vec<i16> = Vec::new();
    let play_rx = std::sync::Mutex::new(play_rx);
    let stream_out = output
        .build_output_stream(
            &out_cfg.into(),
            move |data: &mut [f32], _| {
                let needed = data.len() / out_ch as usize;
                let mut pcm16 = Vec::with_capacity(needed);
                pcm16.extend(leftover.drain(..));
                if let Ok(rx) = play_rx.lock() {
                    while pcm16.len() < needed {
                        match rx.try_recv() {
                            Ok(frame) => {
                                pcm16.extend_from_slice(&upsample(&frame, SAMPLE_RATE, out_rate))
                            }
                            Err(_) => break,
                        }
                    }
                }
                leftover = if pcm16.len() > needed { pcm16.split_off(needed) } else { Vec::new() };
                while pcm16.len() < needed {
                    pcm16.push(0);
                }
                let mut i = 0;
                for frame in data.chunks_mut(out_ch as usize) {
                    let s = pcm16[i] as f32 / 32768.0;
                    i += 1;
                    for ch in frame.iter_mut() {
                        *ch = s;
                    }
                }
            },
            |err| warn!(%err, "output stream"),
            None,
        )
        .map_err(|e| NetError::Other(e.to_string()))?;

    stream_in.play().map_err(|e| NetError::Other(e.to_string()))?;
    stream_out.play().map_err(|e| NetError::Other(e.to_string()))?;

    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(40));
    }
    Ok(())
}

fn downsample_mono(input: &[f32], channels: u16, in_rate: u32, out_rate: u32) -> Vec<i16> {
    let ch = channels.max(1) as usize;
    let frames = input.len() / ch;
    if frames == 0 {
        return Vec::new();
    }
    let ratio = in_rate as f32 / out_rate as f32;
    let out_len = ((frames as f32) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src = ((i as f32) * ratio) as usize;
        if src >= frames {
            break;
        }
        let mut acc = 0.0f32;
        let base = src * ch;
        for c in 0..ch {
            acc += input.get(base + c).copied().unwrap_or(0.0);
        }
        acc /= ch as f32;
        out.push((acc.clamp(-1.0, 1.0) * 32767.0) as i16);
    }
    out
}

fn upsample(input: &[i16], in_rate: u32, out_rate: u32) -> Vec<i16> {
    if input.is_empty() {
        return Vec::new();
    }
    let ratio = out_rate as f32 / in_rate as f32;
    let out_len = ((input.len() as f32) * ratio).round() as usize;
    let mut out = Vec::with_capacity(out_len.max(1));
    for i in 0..out_len {
        let src = ((i as f32) / ratio) as usize;
        out.push(*input.get(src.min(input.len() - 1)).unwrap_or(&0));
    }
    out
}
