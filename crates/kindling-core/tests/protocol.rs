//! Protocol sequences against a scripted fake pedal.

use std::collections::VecDeque;
use std::time::Duration;

use kindling_core::protocol::*;

/// Replies to each host packet with the next scripted list of reports.
struct Fake {
    sent: Vec<Vec<u8>>,
    replies: VecDeque<Vec<Vec<u8>>>,
    pending: VecDeque<Vec<u8>>,
}

impl Fake {
    fn new(replies: Vec<Vec<Vec<u8>>>) -> Self {
        Fake {
            sent: vec![],
            replies: replies.into(),
            pending: VecDeque::new(),
        }
    }
}

impl Transport for Fake {
    fn write(&mut self, r: &[u8; REPORT_SIZE]) -> Result<()> {
        self.sent.push(r[..2 + r[1] as usize].to_vec());
        self.pending
            .extend(self.replies.pop_front().unwrap_or_default());
        Ok(())
    }
    fn read(&mut self, _: Duration) -> Result<Option<[u8; REPORT_SIZE]>> {
        Ok(self.pending.pop_front().map(|m| {
            let mut r = [0u8; REPORT_SIZE];
            r[..m.len()].copy_from_slice(&m);
            r
        }))
    }
}

fn data(chunk: &[u8]) -> Vec<u8> {
    [&[cmd::DATA, chunk.len() as u8][..], chunk].concat()
}

#[test]
fn read_segment_collects_chunks_and_skips_notifications() {
    let payload: Vec<u8> = (0..68).collect();
    let mut d = Device::new(Fake::new(vec![
        vec![vec![cmd::TRANSFER_START, 0]],
        vec![vec![cmd::NOTIFY, 2, 9, 9], data(&payload[..62])],
        vec![data(&payload[62..])],
        vec![vec![cmd::TRANSFER_END, 0]],
    ]));
    let got = d.read_segment(Seg::PresetName, 5).unwrap();
    assert_eq!(got, payload);
    assert_eq!(d.notifications, vec![vec![9, 9]]);
    let t = d.into_transport();
    assert_eq!(t.sent[0], vec![0xC5, 5, 2, 5, 0, 0, 0]);
    assert!(t.sent[1..].iter().all(|p| p == &[0xC0, 0]));
}

#[test]
fn write_segment_sequence() {
    let payload = vec![1u8; 68];
    let ack = || vec![vec![cmd::ACK, 0]];
    let mut d = Device::new(Fake::new(vec![ack(), ack(), ack(), ack(), ack()]));
    d.write_segment(Seg::PresetName, 3, &payload).unwrap();
    let t = d.into_transport();
    assert_eq!(t.sent[0], vec![0xC2, 0]);
    assert_eq!(t.sent[1][..2], [0xC3, 62]);
    assert_eq!(t.sent[2][..2], [0xC3, 6]);
    assert_eq!(t.sent[3][..7], [0xC4, 7, 2, 3, 0, 17, 0]);
    assert_eq!(t.sent[4], vec![0xC6, 3, 2, 3, 0]);
}

#[test]
fn version_and_set_param() {
    let mut d = Device::new(Fake::new(vec![vec![vec![
        0xC0, 8, 0xB5, 3, 4, 1, 6, 2, 0, 0,
    ]]]));
    let v = d.version().unwrap();
    assert_eq!(
        (v.dsp, v.system, v.subtype),
        ([6, 2, 0], [3, 4, 1], Some(0))
    );
    d.set_param(0x12, 1.0).unwrap();
    let t = d.into_transport();
    assert_eq!(t.sent[1], vec![0xC7, 8, 0x12, 0, 0, 0, 0, 0, 0x80, 0x3f]);
}

#[test]
fn stale_replies_are_ignored() {
    // A late "current preset" reply is queued before a read; a stale ACK for another
    // command arrives during the transfer. Neither may break the read.
    let payload: Vec<u8> = (0..8).collect();
    let mut f = Fake::new(vec![
        vec![vec![cmd::TRANSFER_START, 0]],
        vec![vec![cmd::ACK, 1, cmd::SELECT_PRESET], data(&payload)],
        vec![vec![cmd::TRANSFER_END, 0]],
    ]);
    f.pending.push_back(vec![cmd::PRESET_REPLY, 1, 0]);
    let mut d = Device::new(f);
    assert_eq!(d.read_segment(Seg::PresetName, 0).unwrap(), payload);
}

#[test]
fn ack_must_echo_the_command() {
    // An ACK for SELECT_PRESET must not satisfy a commit; the real ACK follows.
    let mut d = Device::new(Fake::new(vec![vec![
        vec![cmd::ACK, 1, cmd::SELECT_PRESET],
        vec![cmd::ACK, 1, cmd::PING],
    ]]));
    assert!(d.ping().unwrap());
}
