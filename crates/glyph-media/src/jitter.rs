use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Playout result from the jitter buffer.
#[derive(Debug, PartialEq, Eq)]
pub enum JitterOutput<T> {
    /// In-order frame ready to be decoded/rendered.
    Frame(T),
    /// Gap detected, but next packet is in buffer containing In-band FEC for the lost frame.
    Fec(T),
    /// Gap detected / packet loss without FEC available. In audio, this triggers Opus PLC.
    Loss,
    /// Not enough packets buffered yet, or buffer exhausted.
    Empty,
}

/// Sequence-aware Jitter Buffer for real-time media streams (Audio & Video).
///
/// Features:
/// - Reorders out-of-order packets.
/// - Buffers for an initial target playout delay (e.g., 40ms) to absorb network jitter.
/// - Detects gaps and produces `JitterOutput::Fec` or `JitterOutput::Loss`.
/// - Drops late / stale packets and prevents buffer bloat.
pub struct JitterBuffer<T> {
    packets: BTreeMap<u32, T>,
    next_seq: Option<u32>,
    target_delay: Duration,
    first_packet_time: Option<Instant>,
    max_capacity: usize,
    last_arrival: Option<Instant>,
    last_nominal_seq: Option<u32>,
    jitter_estimate_ms: f64,
}

impl<T: Clone> JitterBuffer<T> {
    pub fn new(target_delay: Duration, max_capacity: usize) -> Self {
        Self {
            packets: BTreeMap::new(),
            next_seq: None,
            target_delay,
            first_packet_time: None,
            max_capacity,
            last_arrival: None,
            last_nominal_seq: None,
            jitter_estimate_ms: 0.0,
        }
    }

    /// Push a packet into the jitter buffer with its sequence number.
    pub fn push(&mut self, seq: u32, item: T) {
        let now = Instant::now();
        if self.first_packet_time.is_none() {
            self.first_packet_time = Some(now);
        }

        if let (Some(last_arr), Some(last_seq)) = (self.last_arrival, self.last_nominal_seq) {
            let seq_diff = seq.wrapping_sub(last_seq);
            if seq_diff > 0 && seq_diff < 500 {
                let nominal_ms = (seq_diff as f64) * 20.0;
                let actual_ms = now.duration_since(last_arr).as_secs_f64() * 1000.0;
                let d = (actual_ms - nominal_ms).abs();
                self.jitter_estimate_ms += (d - self.jitter_estimate_ms) / 16.0;
            }
        }
        self.last_arrival = Some(now);
        self.last_nominal_seq = Some(seq);

        if let Some(next) = self.next_seq {
            // Check if packet is stale/late: seq is before next_seq
            let diff = seq.wrapping_sub(next);
            if diff > (u32::MAX / 2) {
                // Stale packet that arrived after its playout deadline
                return;
            }
        } else {
            self.next_seq = Some(seq);
        }

        self.packets.insert(seq, item);

        // Enforce maximum capacity to prevent unbounded memory growth on bad network
        while self.packets.len() > self.max_capacity {
            if let Some(&first_key) = self.packets.keys().next() {
                self.packets.remove(&first_key);
                self.next_seq = Some(first_key.wrapping_add(1));
            }
        }
    }

    /// Pop the next in-sequence frame, or report Fec / Loss if a gap occurred.
    pub fn pop(&mut self) -> JitterOutput<T> {
        let Some(first_time) = self.first_packet_time else {
            return JitterOutput::Empty;
        };

        // If we haven't reached target playout delay yet, wait
        if first_time.elapsed() < self.target_delay && self.packets.len() < 2 {
            return JitterOutput::Empty;
        }

        let Some(curr_seq) = self.next_seq else {
            return JitterOutput::Empty;
        };

        if let Some(item) = self.packets.remove(&curr_seq) {
            self.next_seq = Some(curr_seq.wrapping_add(1));
            JitterOutput::Frame(item)
        } else if !self.packets.is_empty() {
            // Packet curr_seq is missing. Check if packet (curr_seq + 1) is already buffered!
            let next_seq_cand = curr_seq.wrapping_add(1);
            if let Some(next_item) = self.packets.get(&next_seq_cand).cloned() {
                // Packet curr_seq + 1 is present and holds In-band FEC for curr_seq.
                // Advance next_seq to next_seq_cand so next pop returns the frame itself.
                self.next_seq = Some(next_seq_cand);
                return JitterOutput::Fec(next_item);
            }

            // Check if the lowest key is ahead of curr_seq.
            if let Some(&lowest) = self.packets.keys().next() {
                let diff = lowest.wrapping_sub(curr_seq);
                if diff > 0 && diff < 500 {
                    // Both curr_seq and curr_seq + 1 missing; report pure loss for PLC.
                    self.next_seq = Some(curr_seq.wrapping_add(1));
                    return JitterOutput::Loss;
                } else if diff >= (u32::MAX / 2) {
                    // Buffer contains older packets, re-align
                    self.next_seq = Some(lowest);
                    if let Some(item) = self.packets.remove(&lowest) {
                        self.next_seq = Some(lowest.wrapping_add(1));
                        return JitterOutput::Frame(item);
                    }
                }
            }
            JitterOutput::Empty
        } else {
            JitterOutput::Empty
        }
    }

    /// Reset jitter buffer state (e.g. on new call session).
    pub fn reset(&mut self) {
        self.packets.clear();
        self.next_seq = None;
        self.first_packet_time = None;
        self.last_arrival = None;
        self.last_nominal_seq = None;
        self.jitter_estimate_ms = 0.0;
    }

    /// Returns estimated network arrival jitter in milliseconds (RFC 3550).
    pub fn jitter_ms(&self) -> u32 {
        self.jitter_estimate_ms.round().clamp(0.0, 500.0) as u32
    }

    pub fn len(&self) -> usize {
        self.packets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.packets.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_jitter_buffer_in_order() {
        let mut jb = JitterBuffer::new(Duration::from_millis(0), 10);
        jb.push(1, "frame 1");
        jb.push(2, "frame 2");
        jb.push(3, "frame 3");

        assert_eq!(jb.pop(), JitterOutput::Frame("frame 1"));
        assert_eq!(jb.pop(), JitterOutput::Frame("frame 2"));
        assert_eq!(jb.pop(), JitterOutput::Frame("frame 3"));
        assert_eq!(jb.pop(), JitterOutput::Empty);
    }

    #[test]
    fn test_jitter_buffer_out_of_order() {
        let mut jb = JitterBuffer::new(Duration::from_millis(0), 10);
        jb.push(1, "frame 1");
        jb.push(3, "frame 3");
        jb.push(2, "frame 2");

        assert_eq!(jb.pop(), JitterOutput::Frame("frame 1"));
        assert_eq!(jb.pop(), JitterOutput::Frame("frame 2"));
        assert_eq!(jb.pop(), JitterOutput::Frame("frame 3"));
    }

    #[test]
    fn test_jitter_buffer_fec_recovery() {
        let mut jb = JitterBuffer::new(Duration::from_millis(0), 10);
        jb.push(1, "frame 1");
        // packet 2 was lost, but packet 3 arrived!
        jb.push(3, "frame 3");

        assert_eq!(jb.pop(), JitterOutput::Frame("frame 1"));
        assert_eq!(jb.pop(), JitterOutput::Fec("frame 3")); // Triggers FEC using frame 3!
        assert_eq!(jb.pop(), JitterOutput::Frame("frame 3")); // Then frame 3 itself!
    }

    #[test]
    fn test_jitter_buffer_burst_packet_loss() {
        let mut jb = JitterBuffer::new(Duration::from_millis(0), 10);
        jb.push(1, "frame 1");
        // burst loss: packet 2 AND packet 3 were both lost! Only packet 4 arrived.
        jb.push(4, "frame 4");

        assert_eq!(jb.pop(), JitterOutput::Frame("frame 1"));
        assert_eq!(jb.pop(), JitterOutput::Loss); // Packet 2: neither 2 nor 3 are present -> pure Loss!
        assert_eq!(jb.pop(), JitterOutput::Fec("frame 4")); // Packet 3: packet 4 is present -> FEC!
        assert_eq!(jb.pop(), JitterOutput::Frame("frame 4")); // Packet 4: Frame!
    }
}
