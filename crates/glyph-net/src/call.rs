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
use crate::media::{
    AudioDecoder, AudioEncoder, Av1Decoder, JitterBuffer, JitterOutput, spawn_video_pipeline,
};

pub const SAMPLE_RATE: u32 = 16_000;
pub const FRAME_SAMPLES: usize = 320; // 20 ms
const TAG_AUDIO_OPUS: u8 = 0x01;
const TAG_VIDEO_AV1: u8 = 0x02;
const TAG_VIDEO_PLI: u8 = 0x03;

#[derive(Clone)]
pub struct CallProtocol {
    inner: Arc<CallInner>,
}

struct CallInner {
    endpoint: Endpoint,
    events: async_channel::Sender<NetEvent>,
    session: Mutex<Option<LiveCall>>,
    muted: Arc<AtomicBool>,
    audio_devices: Arc<parking_lot::RwLock<(Option<String>, Option<String>)>>,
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
                audio_devices: Arc::new(parking_lot::RwLock::new((None, None))),
            }),
        }
    }

    pub fn set_audio_devices(&self, input: Option<String>, output: Option<String>) {
        *self.inner.audio_devices.write() = (input, output);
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
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut slot = self.inner.session.lock().await;
            if let Some(existing) = slot.take() {
                existing.stop.store(true, Ordering::Relaxed);
            }
            *slot = Some(LiveCall { peer, stop: stop.clone() });
        }
        let muted = self.inner.muted.clone();
        muted.store(false, Ordering::Relaxed);
        let events = self.inner.events.clone();
        let session = self.inner.clone();
        let (in_dev, out_dev) = self.inner.audio_devices.read().clone();

        tokio::spawn(async move {
            let _ = events.send(NetEvent::CallConnected { peer }).await;
            if let Err(err) =
                pump_media(peer, send, recv, stop.clone(), muted, events.clone(), in_dev, out_dev).await
            {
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

#[allow(clippy::too_many_arguments)]
async fn pump_media(
    peer: EndpointId,
    mut send: SendStream,
    mut recv: RecvStream,
    stop: Arc<AtomicBool>,
    muted: Arc<AtomicBool>,
    events: async_channel::Sender<NetEvent>,
    in_device: Option<String>,
    out_device: Option<String>,
) -> Result<()> {
    let (capture_rx, playback_tx, _audio) = spawn_audio(stop.clone(), muted, in_device, out_device);
    let mut audio_enc = AudioEncoder::new().ok();
    let mut audio_dec = AudioDecoder::new().ok();
    let mut av1_dec = Av1Decoder::new().ok();

    let mut audio_jitter: JitterBuffer<Vec<u8>> = JitterBuffer::new(Duration::from_millis(40), 50);

    let (mut video_rx, pli_signal) = spawn_video_pipeline(stop.clone(), 640, 480);

    let mut audio_ticker = interval(Duration::from_millis(20));
    let mut audio_seq = 0u32;

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }

        tokio::select! {
            // Audio transmit tick (every 20ms)
            _ = audio_ticker.tick() => {
                let pcm = match capture_rx.try_recv() {
                    Ok(frame) => frame,
                    Err(_) => vec![0i16; FRAME_SAMPLES],
                };

                if let Some(enc) = audio_enc.as_mut() {
                    if let Ok(opus_bytes) = enc.encode(&pcm) {
                        let mut packet = Vec::with_capacity(1 + 4 + opus_bytes.len());
                        packet.push(TAG_AUDIO_OPUS);
                        packet.extend_from_slice(&audio_seq.to_le_bytes());
                        packet.extend_from_slice(&opus_bytes);
                        audio_seq = audio_seq.wrapping_add(1);
                        if let Err(err) = write_frame(&mut send, &packet).await {
                            debug!(%err, "audio send error");
                            break;
                        }
                    }
                } else {
                    // Fallback to raw PCM
                    let mut packet = Vec::with_capacity(4 + pcm.len() * 2);
                    packet.extend_from_slice(&audio_seq.to_le_bytes());
                    for s in pcm {
                        packet.extend_from_slice(&s.to_le_bytes());
                    }
                    audio_seq = audio_seq.wrapping_add(1);
                    if let Err(err) = write_frame(&mut send, &packet).await {
                        debug!(%err, "audio send error");
                        break;
                    }
                }

                // Audio playout from JitterBuffer
                match audio_jitter.pop() {
                    JitterOutput::Frame(packet) => {
                        if let Some(dec) = audio_dec.as_mut()
                            && let Ok(decoded_pcm) = dec.decode(&packet)
                        {
                            let _ = playback_tx.send(decoded_pcm);
                        }
                    }
                    JitterOutput::Loss => {
                        if let Some(dec) = audio_dec.as_mut()
                            && let Ok(plc_pcm) = dec.decode_loss()
                        {
                            let _ = playback_tx.send(plc_pcm);
                        }
                    }
                    JitterOutput::Empty => {}
                }
            }

            // Video transmit (as soon as AV1 encoder finishes a frame)
            video_pkt = video_rx.recv() => {
                if let Some(pkt) = video_pkt {
                    let mut packet = Vec::with_capacity(1 + 4 + 1 + pkt.data.len());
                    packet.push(TAG_VIDEO_AV1);
                    packet.extend_from_slice(&pkt.seq.to_le_bytes());
                    packet.push(if pkt.is_keyframe { 1 } else { 0 });
                    packet.extend_from_slice(&pkt.data);
                    if let Err(err) = write_frame(&mut send, &packet).await {
                        debug!(%err, "video send error");
                        break;
                    }
                }
            }

            // Inbound frame from peer
            frame = read_frame(&mut recv) => {
                match frame {
                    Ok(bytes) => {
                        if bytes.is_empty() {
                            continue;
                        }
                        match bytes[0] {
                            TAG_AUDIO_OPUS if bytes.len() >= 5 => {
                                let seq = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
                                let payload = bytes[5..].to_vec();
                                audio_jitter.push(seq, payload);
                            }
                            TAG_VIDEO_AV1 if bytes.len() >= 6 => {
                                let _seq = u32::from_le_bytes([bytes[1], bytes[2], bytes[3], bytes[4]]);
                                let _is_keyframe = bytes[5] == 1;
                                let av1_data = &bytes[6..];
                                if let Some(dec) = av1_dec.as_mut() {
                                    match dec.decode(av1_data) {
                                        Ok(Some(video_frame)) => {
                                            let _ = events.send(NetEvent::VideoFrameReceived {
                                                peer,
                                                width: video_frame.width,
                                                height: video_frame.height,
                                                rgba: video_frame.rgba,
                                            }).await;
                                        }
                                        Ok(None) => {}
                                        Err(err) => {
                                            debug!(%err, "av1 decode error, requesting keyframe");
                                            let pli_packet = vec![TAG_VIDEO_PLI];
                                            let _ = write_frame(&mut send, &pli_packet).await;
                                        }
                                    }
                                }
                            }
                            TAG_VIDEO_PLI => {
                                debug!(%peer, "received PLI keyframe request");
                                pli_signal.store(true, Ordering::Relaxed);
                            }
                            _ => {
                                // Legacy raw PCM compatibility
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
    in_device: Option<String>,
    out_device: Option<String>,
) -> (std::sync::mpsc::Receiver<Vec<i16>>, std::sync::mpsc::SyncSender<Vec<i16>>, AudioGuard) {
    let (cap_tx, cap_rx) = std::sync::mpsc::sync_channel::<Vec<i16>>(8);
    let (play_tx, play_rx) = std::sync::mpsc::sync_channel::<Vec<i16>>(8);
    let stop_thread = stop.clone();

    std::thread::Builder::new()
        .name("glyph-audio".into())
        .spawn(move || {
            if let Err(err) = run_cpal(stop_thread.clone(), muted, in_device, out_device, cap_tx, play_rx) {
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
    in_device: Option<String>,
    out_device: Option<String>,
    cap_tx: std::sync::mpsc::SyncSender<Vec<i16>>,
    play_rx: std::sync::mpsc::Receiver<Vec<i16>>,
) -> Result<()> {
    use cpal::traits::{DeviceTrait, StreamTrait};
    use crate::media::{find_input_device, find_output_device};

    let host = cpal::default_host();
    let input = find_input_device(&host, in_device.as_deref())
        .ok_or_else(|| NetError::Other("no input device".into()))?;
    let output = find_output_device(&host, out_device.as_deref())
        .ok_or_else(|| NetError::Other("no output device".into()))?;

    let in_cfg = input.default_input_config().map_err(|e| NetError::Other(e.to_string()))?;
    let out_cfg = output.default_output_config().map_err(|e| NetError::Other(e.to_string()))?;

    let in_rate = in_cfg.sample_rate().0;
    let in_ch = in_cfg.channels();
    let out_rate = out_cfg.sample_rate().0;
    let out_ch = out_cfg.channels();

    let mut in_acc: Vec<i16> = Vec::new();
    let stop_in = stop.clone();
    let muted_in = muted.clone();
    let in_stream_cfg: cpal::StreamConfig = in_cfg.clone().into();
    let stream_in = match in_cfg.sample_format() {
        cpal::SampleFormat::F32 => input.build_input_stream(
            &in_stream_cfg,
            move |data: &[f32], _| {
                if stop_in.load(Ordering::Relaxed) || muted_in.load(Ordering::Relaxed) {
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
        ),
        cpal::SampleFormat::I16 => input.build_input_stream(
            &in_stream_cfg,
            move |data: &[i16], _| {
                if stop_in.load(Ordering::Relaxed) || muted_in.load(Ordering::Relaxed) {
                    return;
                }
                let f32_data: Vec<f32> = data.iter().map(|&s| s as f32 / 32768.0).collect();
                let mono = downsample_mono(&f32_data, in_ch, in_rate, SAMPLE_RATE);
                in_acc.extend_from_slice(&mono);
                while in_acc.len() >= FRAME_SAMPLES {
                    let frame: Vec<i16> = in_acc.drain(..FRAME_SAMPLES).collect();
                    let _ = cap_tx.try_send(frame);
                }
            },
            |err| warn!(%err, "input stream"),
            None,
        ),
        fmt => return Err(NetError::Other(format!("unsupported input format {fmt:?}"))),
    }
    .map_err(|e| NetError::Other(e.to_string()))?;

    let mut leftover: Vec<i16> = Vec::new();
    let play_rx = std::sync::Mutex::new(play_rx);
    let stream_out = output
        .build_output_stream(
            &out_cfg.into(),
            move |data: &mut [f32], _| {
                let needed = data.len() / out_ch as usize;
                let mut pcm16 = Vec::with_capacity(needed);
                pcm16.append(&mut leftover);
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
                for (i, frame) in data.chunks_mut(out_ch as usize).enumerate() {
                    let s = pcm16[i] as f32 / 32768.0;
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
