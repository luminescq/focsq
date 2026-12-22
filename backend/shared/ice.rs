//! Card p3-ice-in-channel: the ICE checks a stream opens with and keeps going, as a relayed VK call's (plan CARD6-ICE §3).
//! Shared by the core and the server, so both build and read one form.
//!
//! - **The credentials** come from the connection password, not from signalling (csqtt has none): the client draws its
//!   ufrag `C` once a run; the server's ufrag `S` and both pwds derive from the password's ICE key and `C`
//!   ([`IceKey::pair`]). A pwd never travels; a check's MESSAGE-INTEGRITY is keyed by the receiver's.
//! - **The messages** are VK's Android app's (VK 8.186, measured 2026-12-12, plan §3.2): the client's check is the
//!   relayed controlling side's, the server's the controlled side's, an answer the same three attributes on both.
//! - **The look** ([`Look`], the operator 2026-12-12 «Yes, in card 6», M1): a stream looks like the client of the call
//!   service its relay is — VK's Android app on VK's relays, a browser guest on VK Teams' and Dion's — and the server like
//!   that call's other end: VK's app, a browser peer (Teams' guests' calls stay peer to peer), Dion's SFU. The server
//!   reads the look from the check (its ufrag's length, USE-CANDIDATE), so no word says it.
//! - **The freshness tag** ([`IceKey::tag`]): the last 4 characters of a client check's transaction id carry the minute
//!   it was made, sealed by the password's key, so a server under the lock (D11) opens an address only for a check made
//!   in the last ten minutes and never seen before. To an observer the 12 characters are base64 drawn like any other.
#![allow(dead_code)]

use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use sha2::Sha256;
use std::net::{IpAddr, SocketAddr};

pub const MAGIC_COOKIE: u32 = 0x2112_a442;
pub const BINDING_REQUEST: u16 = 0x0001;
pub const BINDING_SUCCESS: u16 = 0x0101;
pub const SEND_INDICATION: u16 = 0x0016;
pub const DATA_INDICATION: u16 = 0x0017;

const ATTR_USERNAME: u16 = 0x0006;
const ATTR_MESSAGE_INTEGRITY: u16 = 0x0008;
const ATTR_XOR_PEER_ADDRESS: u16 = 0x0012;
const ATTR_DATA: u16 = 0x0013;
const ATTR_XOR_MAPPED_ADDRESS: u16 = 0x0020;
const ATTR_PRIORITY: u16 = 0x0024;
const ATTR_USE_CANDIDATE: u16 = 0x0025;
/// VK's own attribute: on every Binding the app's controlling side sends, never on an answer or a controlled check
const ATTR_VK: u16 = 0x8021;
const VK_VALUE: [u8; 4] = [0xfc, 0x09, 0xb4, 0x6f];
const ATTR_FINGERPRINT: u16 = 0x8028;
const ATTR_ICE_CONTROLLED: u16 = 0x8029;
const ATTR_ICE_CONTROLLING: u16 = 0x802a;
/// libwebrtc's renomination: the controlling side's nominating checks carry it (value 1), before PRIORITY
const ATTR_NOMINATION: u16 = 0xc001;
const ATTR_NETWORK_INFO: u16 = 0xc057;
const FINGERPRINT_XOR: u32 = 0x5354_554e;

/// The longest STUN message the server's classifier takes (a check is 112 bytes at most).
pub const MAX_LEN: usize = 548;
/// A ufrag's length: libwebrtc's 4 base64 characters (both sides measured).
pub const UFRAG_LEN: usize = 4;
/// Dion's SFU's ufrag: 16 characters (M1).
pub const SFU_UFRAG_LEN: usize = 16;
/// A pwd's length: libwebrtc's 24 characters.
pub const PWD_LEN: usize = 24;
/// The tag's minutes: a check's minute is read within this many of the reader's own (F22's 600-s window).
pub const FRESH_SLOTS: u32 = 10;

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// PRIORITY of VK's app's relayed controlling checks: prflx type 110, local preference 32 545, the low byte 0 as the app
/// sends it.
pub const CLIENT_PRIORITY: u32 = (110 << 24) | (32_545 << 8);
/// PRIORITY of a browser's checks and of VK's app's controlled side: local preference 32 545, component 1 (M0, M1).
pub const PEER_PRIORITY: u32 = (110 << 24) | (32_545 << 8) | 255;
/// PRIORITY of Dion's SFU's checks: a host candidate's (type 126, local preference 65 535, component 1, M1).
pub const SFU_PRIORITY: u32 = (126 << 24) | (65_535 << 8) | 255;
/// GOOG-NETWORK-INFO's cost: a Wi-Fi network's (VK's app on Wi-Fi sends 10, on mobile data 900; a phone's browser the
/// same; the core does not know which, plan §3.2's reversal, and the server is no phone).
pub const NETWORK_COST: u16 = 10;

/// Which call service's client a stream's checks look like — and so which other end the server plays.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Look {
    /// VK's Android app at both ends (VK's relays).
    #[default]
    Vk,
    /// A browser guest and a browser peer (VK Teams' relays: its guests' calls stay peer to peer, M1).
    Teams,
    /// A browser guest and Dion's SFU (Dion's relays).
    Dion,
}

impl Look {
    /// The server's ufrag length in this look's checks.
    pub fn server_ufrag_len(self) -> usize {
        if self == Self::Dion { SFU_UFRAG_LEN } else { UFRAG_LEN }
    }

    /// A browser's checks: USE-CANDIDATE on each, no VK attribute, no separate nominating check.
    pub fn browser(self) -> bool {
        self != Self::Vk
    }

    /// The client's consent gap: VK's app 2.51 s, a browser 2.656 s (M0, M1).
    pub fn client_consent_ms(self) -> (u32, u32) {
        if self.browser() { (2_620, 2_690) } else { (2_300, 2_700) }
    }

    /// The server's own consent gap: VK's app 2.506 s, a browser peer 2.656 s, Dion's SFU 2.000 s (M0, M1).
    pub fn server_consent_ms(self) -> (u64, u64) {
        match self {
            Self::Vk => (2_300, 2_700),
            Self::Teams => (2_620, 2_690),
            Self::Dion => (1_950, 2_050),
        }
    }

    /// The look of a client's check, as the server reads it: an SFU's ufrag → Dion; USE-CANDIDATE → a browser (Teams);
    /// else VK's app.
    pub fn of_check(message: &Message<'_>) -> Self {
        match message.ufrags() {
            Some((server, _)) if server.len() == SFU_UFRAG_LEN => Self::Dion,
            _ if message.find(ATTR_USE_CANDIDATE).is_some() => Self::Teams,
            _ => Self::Vk,
        }
    }
}

/// The STUN test of the server's classifier (plan §3.6): first byte 0 or 1, the magic cookie, the length field the
/// datagram's own, at most [`MAX_LEN`]. Data (first byte ≥ 0x80) fails the first test.
#[inline(always)]
pub fn is_stun(packet: &[u8]) -> bool {
    packet.len() >= 20
        && packet[0] < 2
        && packet.len() <= MAX_LEN
        && packet[4..8] == MAGIC_COOKIE.to_be_bytes()
        && usize::from(u16::from_be_bytes([packet[2], packet[3]])) + 20 == packet.len()
}

fn b64_into(input: &[u8], out: &mut [u8]) {
    // 3 bytes → 4 characters; `out` is filled from as many whole groups as it needs
    for (index, slot) in out.iter_mut().enumerate() {
        let group = index / 4;
        let bits = (u32::from(input[group * 3]) << 16)
            | (u32::from(input[group * 3 + 1]) << 8)
            | u32::from(input[group * 3 + 2]);
        *slot = B64[((bits >> (18 - 6 * (index % 4))) & 63) as usize];
    }
}

fn b64_value(character: u8) -> Option<u32> {
    B64.iter().position(|&c| c == character).map(|v| v as u32)
}

/// Base64 characters drawn from random bytes: the low six bits of each pick one of the 64 alike.
pub fn draw(random: &[u8], out: &mut [u8]) {
    for (slot, byte) in out.iter_mut().zip(random) {
        *slot = B64[usize::from(byte & 63)];
    }
}

/// A password's ICE key: HKDF over its wrap key, so the password itself is never at hand here.
#[derive(Clone)]
pub struct IceKey(Hmac<Sha256>);

/// One run's credentials: the client's ufrag `c`, the server's `s` (its first `s_len` characters: 4, or Dion's SFU's 16),
/// the server's pwd `ps` (keys the client's checks and the server's answers) and the client's `pc` (the server's checks
/// and the client's answers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pair {
    pub c: [u8; UFRAG_LEN],
    s: [u8; SFU_UFRAG_LEN],
    s_len: usize,
    pub ps: [u8; PWD_LEN],
    pub pc: [u8; PWD_LEN],
}

impl Pair {
    pub fn s(&self) -> &[u8] {
        &self.s[..self.s_len]
    }

    /// USERNAME of the client's checks, the receiver's ufrag first (RFC 8445 §7.2.2): `S:C`.
    pub fn client_username(&self) -> Vec<u8> {
        [self.s(), b":", &self.c].concat()
    }

    /// USERNAME of the server's checks: `C:S`.
    pub fn server_username(&self) -> Vec<u8> {
        [&self.c[..], b":", self.s()].concat()
    }
}

impl IceKey {
    pub fn of(wrap_key: &[u8; 32]) -> Self {
        // 32 bytes is within HKDF-SHA256's reach: the expand cannot fail
        let mut key = [0u8; 64];
        let _ = Hkdf::<Sha256>::new(Some(b"csqtt ice v1"), wrap_key).expand(b"key", &mut key[..32]);
        // HMAC pads a short key with zeros to its block: the 64-byte block is the same key, and no error path
        Self(<Hmac<Sha256> as KeyInit>::new(&key.into()))
    }

    fn mac(&self, label: &[u8], data: &[u8]) -> [u8; 32] {
        let mut mac = self.0.clone();
        mac.update(label);
        mac.update(data);
        mac.finalize().into_bytes().into()
    }

    /// The server's ufrag for the client's `c`, 16 characters, of which a look takes the first 4 or all — one HMAC, what
    /// the server tries for each password on a check from a new address (24 bits at the least: a false match about 1 in
    /// 16.7 M a password).
    pub fn server_ufrag(&self, c: &[u8; UFRAG_LEN]) -> [u8; SFU_UFRAG_LEN] {
        let mut out = [0u8; SFU_UFRAG_LEN];
        b64_into(&self.mac(b"su", c), &mut out);
        out
    }

    /// The run's pair for `c` in `look`.
    pub fn pair(&self, c: [u8; UFRAG_LEN], look: Look) -> Pair {
        self.pair_with(c, self.server_ufrag(&c), look.server_ufrag_len())
    }

    fn pair_with(&self, c: [u8; UFRAG_LEN], s: [u8; SFU_UFRAG_LEN], s_len: usize) -> Pair {
        let mut ps = [0u8; PWD_LEN];
        let mut pc = [0u8; PWD_LEN];
        b64_into(&self.mac(b"sp", &c), &mut ps);
        b64_into(&self.mac(b"cp", &c), &mut pc);
        Pair { c, s, s_len, ps, pc }
    }

    /// The pair a check names, if its `S` is this password's for its `C` (either length): one HMAC to tell, three when
    /// it is.
    pub fn pair_of(&self, c: &[u8; UFRAG_LEN], s: &[u8]) -> Option<Pair> {
        let full = self.server_ufrag(c);
        if !(s.len() == UFRAG_LEN || s.len() == SFU_UFRAG_LEN) || full[..s.len()] != *s {
            return None;
        }
        Some(self.pair_with(*c, full, s.len()))
    }

    /// The 4 tag characters for a client check whose first 8 id characters are `drawn`, made in minute `slot` (Unix
    /// time / 60): the minute's low 24 bits under a keystream from the drawn 8 — one HMAC to make, one to read.
    pub fn tag(&self, drawn: &[u8; 8], slot: u32) -> [u8; 4] {
        let stream = self.mac(b"t", drawn);
        let sealed = (slot & 0x00ff_ffff)
            ^ ((u32::from(stream[0]) << 16) | (u32::from(stream[1]) << 8) | u32::from(stream[2]));
        let bytes = [(sealed >> 16) as u8, (sealed >> 8) as u8, sealed as u8];
        let mut out = [0u8; 4];
        b64_into(&bytes, &mut out);
        out
    }

    /// The minute a client check's id says it was made, the one nearest `now_slot` with its low 24 bits; None for an id
    /// whose last 4 characters are not base64.
    pub fn slot_of(&self, transaction: &[u8; 12], now_slot: u32) -> Option<u32> {
        let mut sealed = 0u32;
        for &character in &transaction[8..] {
            sealed = (sealed << 6) | b64_value(character)?;
        }
        let drawn: [u8; 8] = transaction[..8].try_into().ok()?;
        let stream = self.mac(b"t", &drawn);
        let low = sealed
            ^ ((u32::from(stream[0]) << 16) | (u32::from(stream[1]) << 8) | u32::from(stream[2]));
        let base = now_slot & !0x00ff_ffff;
        let candidates = [base.wrapping_sub(1 << 24) | low, base | low, base.wrapping_add(1 << 24) | low];
        candidates.into_iter().min_by_key(|candidate| candidate.abs_diff(now_slot))
    }
}

/// Whether a minute read from a check is within [`FRESH_SLOTS`] of the reader's.
pub fn fresh(slot: u32, now_slot: u32) -> bool {
    slot.abs_diff(now_slot) <= FRESH_SLOTS
}

/// A client check's transaction id: 8 drawn characters (from `random`) and the tag of `slot`.
pub fn client_transaction(key: &IceKey, random: &[u8; 8], slot: u32) -> [u8; 12] {
    let mut drawn = [0u8; 8];
    draw(random, &mut drawn);
    let mut id = [0u8; 12];
    id[..8].copy_from_slice(&drawn);
    id[8..].copy_from_slice(&key.tag(&drawn, slot));
    id
}

/// Any other id (the server's checks, a Send indication): 12 drawn characters, as card 1 draws TURN's.
pub fn drawn_transaction(random: &[u8; 12]) -> [u8; 12] {
    let mut id = [0u8; 12];
    draw(random, &mut id);
    id
}

/// MESSAGE-INTEGRITY's HMAC-SHA1, keyed by a pwd (short-term credentials: the pwd itself, zero-padded to the block).
/// HMAC-SHA1 keyed by a pwd (short-term credentials: the pwd itself, at most a block): 24 characters here, any length in
/// RFC 5769's vectors.
fn sha1_mac(pwd: &[u8]) -> Hmac<Sha1> {
    let mut key = [0u8; 64];
    key[..pwd.len()].copy_from_slice(pwd);
    <Hmac<Sha1> as KeyInit>::new(&key.into())
}

struct Builder {
    bytes: Vec<u8>,
}

impl Builder {
    fn new(kind: u16, transaction: &[u8; 12]) -> Self {
        let mut bytes = Vec::with_capacity(128);
        bytes.extend_from_slice(&kind.to_be_bytes());
        bytes.extend_from_slice(&[0, 0]);
        bytes.extend_from_slice(&MAGIC_COOKIE.to_be_bytes());
        bytes.extend_from_slice(transaction);
        Self { bytes }
    }

    fn attribute(mut self, kind: u16, value: &[u8]) -> Self {
        self.bytes.extend_from_slice(&kind.to_be_bytes());
        self.bytes.extend_from_slice(&(value.len() as u16).to_be_bytes());
        self.bytes.extend_from_slice(value);
        while self.bytes.len() % 4 != 0 {
            self.bytes.push(0);
        }
        self
    }

    fn set_length(&mut self, trailing: usize) {
        let length = (self.bytes.len() - 20 + trailing) as u16;
        self.bytes[2..4].copy_from_slice(&length.to_be_bytes());
    }

    /// MESSAGE-INTEGRITY (keyed by a pwd, short-term credentials) and FINGERPRINT, as every check and answer ends.
    fn finish_signed(mut self, pwd: &[u8; PWD_LEN]) -> Vec<u8> {
        self.set_length(24);
        let mut mac = sha1_mac(pwd);
        mac.update(&self.bytes);
        let integrity: [u8; 20] = mac.finalize().into_bytes().into();
        self = self.attribute(ATTR_MESSAGE_INTEGRITY, &integrity);
        self.set_length(8);
        let fingerprint = crc32(&self.bytes) ^ FINGERPRINT_XOR;
        self = self.attribute(ATTR_FINGERPRINT, &fingerprint.to_be_bytes());
        self.bytes
    }

    fn finish(mut self) -> Vec<u8> {
        self.set_length(0);
        self.bytes
    }
}

fn xor_address(address: SocketAddr, transaction: &[u8; 12]) -> Vec<u8> {
    let port = address.port() ^ (MAGIC_COOKIE >> 16) as u16;
    let mut value = vec![0u8];
    match address.ip() {
        IpAddr::V4(ip) => {
            value.push(1);
            value.extend_from_slice(&port.to_be_bytes());
            let ip = u32::from(ip) ^ MAGIC_COOKIE;
            value.extend_from_slice(&ip.to_be_bytes());
        }
        IpAddr::V6(ip) => {
            value.push(2);
            value.extend_from_slice(&port.to_be_bytes());
            let mut mask = [0u8; 16];
            mask[..4].copy_from_slice(&MAGIC_COOKIE.to_be_bytes());
            mask[4..].copy_from_slice(transaction);
            for (byte, mask) in ip.octets().iter().zip(mask) {
                value.push(byte ^ mask);
            }
        }
    }
    value
}

fn read_xor_address(value: &[u8], transaction: &[u8; 12]) -> Option<SocketAddr> {
    if value.len() < 4 {
        return None;
    }
    let port = u16::from_be_bytes([value[2], value[3]]) ^ (MAGIC_COOKIE >> 16) as u16;
    match (value[1], value.len()) {
        (1, 8) => {
            let ip = u32::from_be_bytes([value[4], value[5], value[6], value[7]]) ^ MAGIC_COOKIE;
            Some(SocketAddr::new(IpAddr::V4(ip.into()), port))
        }
        (2, 20) => {
            let mut mask = [0u8; 16];
            mask[..4].copy_from_slice(&MAGIC_COOKIE.to_be_bytes());
            mask[4..].copy_from_slice(transaction);
            let mut octets = [0u8; 16];
            for (index, octet) in octets.iter_mut().enumerate() {
                *octet = value[4 + index] ^ mask[index];
            }
            Some(SocketAddr::new(IpAddr::V6(octets.into()), port))
        }
        _ => None,
    }
}

fn network_info(network_id: u16) -> [u8; 4] {
    let mut network = [0u8; 4];
    network[..2].copy_from_slice(&network_id.to_be_bytes());
    network[2..].copy_from_slice(&NETWORK_COST.to_be_bytes());
    network
}

/// The client's check, keyed by `ps`. VK's app (relayed, controlling; 104 bytes, 112 with the nomination that follows the
/// pair's first answer): `0x8021 USERNAME GOOG-NETWORK-INFO ICE-CONTROLLING [0xC001] PRIORITY MESSAGE-INTEGRITY
/// FINGERPRINT`. A browser (Teams, Dion: 100 / 112 bytes): `USERNAME GOOG-NETWORK-INFO ICE-CONTROLLING USE-CANDIDATE
/// PRIORITY MESSAGE-INTEGRITY FINGERPRINT` on every check, `nominate` meaning nothing more.
pub fn client_check(
    pair: &Pair,
    transaction: &[u8; 12],
    tie_breaker: &[u8; 8],
    network_id: u16,
    nominate: bool,
    look: Look,
) -> Vec<u8> {
    if look.browser() {
        return Builder::new(BINDING_REQUEST, transaction)
            .attribute(ATTR_USERNAME, &pair.client_username())
            .attribute(ATTR_NETWORK_INFO, &network_info(network_id))
            .attribute(ATTR_ICE_CONTROLLING, tie_breaker)
            .attribute(ATTR_USE_CANDIDATE, &[])
            .attribute(ATTR_PRIORITY, &PEER_PRIORITY.to_be_bytes())
            .finish_signed(&pair.ps);
    }
    let mut builder = Builder::new(BINDING_REQUEST, transaction)
        .attribute(ATTR_VK, &VK_VALUE)
        .attribute(ATTR_USERNAME, &pair.client_username())
        .attribute(ATTR_NETWORK_INFO, &network_info(network_id))
        .attribute(ATTR_ICE_CONTROLLING, tie_breaker);
    if nominate {
        builder = builder.attribute(ATTR_NOMINATION, &1u32.to_be_bytes());
    }
    builder
        .attribute(ATTR_PRIORITY, &CLIENT_PRIORITY.to_be_bytes())
        .finish_signed(&pair.ps)
}

/// The server's check, keyed by `pc`. As VK's app or a browser peer (controlled, 96 bytes): `USERNAME GOOG-NETWORK-INFO
/// ICE-CONTROLLED PRIORITY MESSAGE-INTEGRITY FINGERPRINT`, no 0x8021 (the controlled side sends none). As Dion's SFU (100
/// bytes): `USERNAME ICE-CONTROLLED PRIORITY MESSAGE-INTEGRITY FINGERPRINT`, a host's PRIORITY, no network info.
pub fn server_check(pair: &Pair, transaction: &[u8; 12], tie_breaker: &[u8; 8], network_id: u16, look: Look) -> Vec<u8> {
    let builder = Builder::new(BINDING_REQUEST, transaction).attribute(ATTR_USERNAME, &pair.server_username());
    if look == Look::Dion {
        return builder
            .attribute(ATTR_ICE_CONTROLLED, tie_breaker)
            .attribute(ATTR_PRIORITY, &SFU_PRIORITY.to_be_bytes())
            .finish_signed(&pair.pc);
    }
    builder
        .attribute(ATTR_NETWORK_INFO, &network_info(network_id))
        .attribute(ATTR_ICE_CONTROLLED, tie_breaker)
        .attribute(ATTR_PRIORITY, &PEER_PRIORITY.to_be_bytes())
        .finish_signed(&pair.pc)
}

/// An answer (both sides, 64 bytes): `XOR-MAPPED-ADDRESS MESSAGE-INTEGRITY FINGERPRINT`, the check's id, keyed by the
/// pwd the check was keyed by; `mapped` is where the check came from as the answering side sees it.
pub fn answer(transaction: &[u8; 12], mapped: SocketAddr, pwd: &[u8; PWD_LEN]) -> Vec<u8> {
    Builder::new(BINDING_SUCCESS, transaction)
        .attribute(ATTR_XOR_MAPPED_ADDRESS, &xor_address(mapped, transaction))
        .finish_signed(pwd)
}

/// A Send indication carrying `data` to `peer` (VK's app: `XOR-PEER-ADDRESS DATA`, unsigned, no FINGERPRINT).
pub fn send_indication(transaction: &[u8; 12], peer: SocketAddr, data: &[u8]) -> Vec<u8> {
    Builder::new(SEND_INDICATION, transaction)
        .attribute(ATTR_XOR_PEER_ADDRESS, &xor_address(peer, transaction))
        .attribute(ATTR_DATA, data)
        .finish()
}

/// A Data indication as VK's relay sends one (`DATA XOR-PEER-ADDRESS FINGERPRINT`), for the tests' relay.
pub fn data_indication(transaction: &[u8; 12], peer: SocketAddr, data: &[u8]) -> Vec<u8> {
    let mut builder = Builder::new(DATA_INDICATION, transaction)
        .attribute(ATTR_DATA, data)
        .attribute(ATTR_XOR_PEER_ADDRESS, &xor_address(peer, transaction));
    builder.set_length(8);
    let fingerprint = crc32(&builder.bytes) ^ FINGERPRINT_XOR;
    builder.attribute(ATTR_FINGERPRINT, &fingerprint.to_be_bytes()).bytes
}

/// A parsed STUN message: its type, id and attributes (borrowed).
pub struct Message<'a> {
    pub kind: u16,
    pub transaction: [u8; 12],
    raw: &'a [u8],
}

impl<'a> Message<'a> {
    /// A whole STUN message (the length field the datagram's) with well-formed attributes, or None.
    pub fn parse(raw: &'a [u8]) -> Option<Self> {
        if raw.len() < 20 || raw[0] & 0xc0 != 0 || raw[4..8] != MAGIC_COOKIE.to_be_bytes() {
            return None;
        }
        if usize::from(u16::from_be_bytes([raw[2], raw[3]])) + 20 != raw.len() {
            return None;
        }
        let message = Self {
            kind: u16::from_be_bytes([raw[0], raw[1]]),
            transaction: raw[8..20].try_into().ok()?,
            raw,
        };
        let mut offset = 20;
        while offset < raw.len() {
            let (_, _, next) = message.attribute_at(offset)?;
            offset = next;
        }
        Some(message)
    }

    fn attribute_at(&self, offset: usize) -> Option<(u16, &'a [u8], usize)> {
        let raw = self.raw;
        if offset + 4 > raw.len() {
            return None;
        }
        let kind = u16::from_be_bytes([raw[offset], raw[offset + 1]]);
        let length = usize::from(u16::from_be_bytes([raw[offset + 2], raw[offset + 3]]));
        let end = offset + 4 + length;
        let next = end + (4 - length % 4) % 4;
        if next > raw.len() {
            return None;
        }
        Some((kind, &raw[offset + 4..end], next))
    }

    fn find(&self, target: u16) -> Option<(usize, &'a [u8])> {
        let mut offset = 20;
        while offset < self.raw.len() {
            let (kind, value, next) = self.attribute_at(offset)?;
            if kind == target {
                return Some((offset, value));
            }
            // RFC 5389 §15.4: past MESSAGE-INTEGRITY only FINGERPRINT counts — anything else there is unauthenticated (an
            // on-path party could add USE-CANDIDATE and change the look the server plays, review A's F5)
            if kind == ATTR_MESSAGE_INTEGRITY && target != ATTR_FINGERPRINT {
                return None;
            }
            offset = next;
        }
        None
    }

    pub fn attribute(&self, target: u16) -> Option<&'a [u8]> {
        self.find(target).map(|(_, value)| value)
    }

    /// The attribute types in order (the tests pin each message's list).
    pub fn attribute_kinds(&self) -> Vec<u16> {
        let mut kinds = Vec::new();
        let mut offset = 20;
        while let Some((kind, _, next)) = self.attribute_at(offset) {
            kinds.push(kind);
            offset = next;
        }
        kinds
    }

    /// The USERNAME of a check, `<receiver>:<sender>`: the two ufrags, each 4 or 16 characters.
    pub fn ufrags(&self) -> Option<(&'a [u8], &'a [u8])> {
        let value = self.attribute(ATTR_USERNAME)?;
        let colon = value.iter().position(|&byte| byte == b':')?;
        let (first, second) = (&value[..colon], &value[colon + 1..]);
        let fits = |ufrag: &[u8]| ufrag.len() == UFRAG_LEN || ufrag.len() == SFU_UFRAG_LEN;
        (fits(first) && fits(second)).then_some((first, second))
    }

    pub fn xor_peer_address(&self) -> Option<SocketAddr> {
        read_xor_address(self.attribute(ATTR_XOR_PEER_ADDRESS)?, &self.transaction)
    }

    pub fn xor_mapped_address(&self) -> Option<SocketAddr> {
        read_xor_address(self.attribute(ATTR_XOR_MAPPED_ADDRESS)?, &self.transaction)
    }

    pub fn data(&self) -> Option<&'a [u8]> {
        self.attribute(ATTR_DATA)
    }

    pub fn is_controlling(&self) -> bool {
        self.find(ATTR_ICE_CONTROLLING).is_some()
    }

    /// MESSAGE-INTEGRITY under `pwd` (and FINGERPRINT, when there is one): one HMAC-SHA1 and one CRC.
    pub fn verify(&self, pwd: &[u8; PWD_LEN]) -> bool {
        self.verify_key(pwd)
    }

    fn verify_key(&self, pwd: &[u8]) -> bool {
        let Some((offset, integrity)) = self.find(ATTR_MESSAGE_INTEGRITY) else {
            return false;
        };
        if integrity.len() != 20 {
            return false;
        }
        if let Some((fp_offset, value)) = self.find(ATTR_FINGERPRINT) {
            let mut header = [0u8; 4];
            header[..2].copy_from_slice(&self.raw[..2]);
            header[2..].copy_from_slice(&((fp_offset + 8 - 20) as u16).to_be_bytes());
            let crc = crc32_parts(&[&header, &self.raw[4..fp_offset]]) ^ FINGERPRINT_XOR;
            if value != crc.to_be_bytes() {
                return false;
            }
        }
        let mut header = [0u8; 4];
        header[..2].copy_from_slice(&self.raw[..2]);
        header[2..].copy_from_slice(&((offset + 24 - 20) as u16).to_be_bytes());
        let mut mac = sha1_mac(pwd);
        mac.update(&header);
        mac.update(&self.raw[4..offset]);
        mac.verify_slice(integrity).is_ok()
    }
}

const CRC_TABLE: [u32; 256] = {
    let mut table = [0u32; 256];
    let mut index = 0;
    while index < 256 {
        let mut value = index as u32;
        let mut bit = 0;
        while bit < 8 {
            value = if value & 1 != 0 { 0xedb8_8320 ^ (value >> 1) } else { value >> 1 };
            bit += 1;
        }
        table[index] = value;
        index += 1;
    }
    table
};

fn crc32_parts(parts: &[&[u8]]) -> u32 {
    let mut crc = !0u32;
    for part in parts {
        for &byte in *part {
            crc = CRC_TABLE[((crc ^ u32::from(byte)) & 0xff) as usize] ^ (crc >> 8);
        }
    }
    !crc
}

fn crc32(bytes: &[u8]) -> u32 {
    crc32_parts(&[bytes])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> IceKey {
        IceKey::of(&[7u8; 32])
    }

    fn kinds(packet: &[u8]) -> Vec<u16> {
        Message::parse(packet).unwrap().attribute_kinds()
    }

    #[test]
    fn crc32_is_the_ieee_one() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    /// Card p3-server-panel-fixes: the app's check from outside (deploy `Outside.kt`, `IceProbe`) builds a browser-look
    /// opening check in Kotlin, from the connection's password to the bytes; this one vector, held by both sides' tests,
    /// keeps the two from drifting apart unseen. The password's wrap key as the server derives it (`derive_wrap_key`).
    #[test]
    fn the_outside_checks_vector() {
        let mut wrap = [0u8; 32];
        Hkdf::<Sha256>::new(Some(b"CSQTT-WRAP-v1"), b"outside-check-password")
            .expand(b"rtp-obfs/chacha20poly1305", &mut wrap)
            .unwrap();
        let key = IceKey::of(&wrap);
        let pair = key.pair(*b"Out1", Look::Teams);
        let transaction = client_transaction(&key, &[1, 2, 3, 4, 5, 6, 7, 8], 29_500_000);
        let check = client_check(&pair, &transaction, &[9; 8], 7, false, Look::Teams);
        let hex: String = check.iter().map(|byte| format!("{byte:02x}")).collect();
        assert_eq!(hex, "000100502112a44242434445464748494c51776f000600094c4d72763a4f757431000000c05700040007000a802a0008090909090909090900250000002400046e7f21ff000800147fb3c550fff9810a566300c837314e3d6bfe2eb6802800046d9381c2");
        // and the server takes it as a fresh opening check of that password, in the browser look
        let message = Message::parse(&check).unwrap();
        assert_eq!(Look::of_check(&message), Look::Teams);
        assert_eq!(key.slot_of(&transaction, 29_500_003), Some(29_500_000));
    }

    /// Review A's F5: an attribute added after MESSAGE-INTEGRITY (FINGERPRINT made again) is not read — the check still
    /// verifies (MESSAGE-INTEGRITY covers what precedes it) and keeps its look.
    #[test]
    fn nothing_after_message_integrity_is_read_but_fingerprint() {
        let pair = key().pair(*b"wxyz", Look::Vk);
        let check = client_check(&pair, &client_transaction(&key(), &[5; 8], 100), &[1; 8], 1, false, Look::Vk);
        let fp = check.len() - 8;
        let mut tampered = check[..fp].to_vec();
        tampered.extend_from_slice(&[0x00, 0x25, 0, 0]); // USE-CANDIDATE: a browser's mark
        let length = (tampered.len() + 8 - 20) as u16;
        tampered[2..4].copy_from_slice(&length.to_be_bytes());
        let crc = crc32(&tampered) ^ FINGERPRINT_XOR;
        tampered.extend_from_slice(&[0x80, 0x28, 0, 4]);
        tampered.extend_from_slice(&crc.to_be_bytes());
        let message = Message::parse(&tampered).unwrap();
        assert!(message.verify(&pair.ps));
        assert_eq!(message.attribute(ATTR_USE_CANDIDATE), None);
        assert_eq!(Look::of_check(&message), Look::Vk);
        assert_eq!(Look::of_check(&Message::parse(&check).unwrap()), Look::Vk);
    }

    /// A second implementation's word (plan §7): RFC 5769's sample request and IPv4 response, as published — its
    /// MESSAGE-INTEGRITY and FINGERPRINT verify here, its USERNAME (padded with spaces, not zeros) reads as two ufrags,
    /// its XOR-MAPPED-ADDRESS as 192.0.2.1:32853; a byte changed in any attribute's value, the request no longer verifies.
    #[test]
    fn rfc_5769s_vectors_verify_and_read() {
        const PWD: &[u8] = b"VOkJxbRl1RmTxUk/WvJxBt";
        let request: &[u8] = &[
            0x00, 0x01, 0x00, 0x58, 0x21, 0x12, 0xa4, 0x42, 0xb7, 0xe7, 0xa7, 0x01, 0xbc, 0x34, 0xd6, 0x86, 0xfa, 0x87,
            0xdf, 0xae, 0x80, 0x22, 0x00, 0x10, 0x53, 0x54, 0x55, 0x4e, 0x20, 0x74, 0x65, 0x73, 0x74, 0x20, 0x63, 0x6c,
            0x69, 0x65, 0x6e, 0x74, 0x00, 0x24, 0x00, 0x04, 0x6e, 0x00, 0x01, 0xff, 0x80, 0x29, 0x00, 0x08, 0x93, 0x2f,
            0xf9, 0xb1, 0x51, 0x26, 0x3b, 0x36, 0x00, 0x06, 0x00, 0x09, 0x65, 0x76, 0x74, 0x6a, 0x3a, 0x68, 0x36, 0x76,
            0x59, 0x20, 0x20, 0x20, 0x00, 0x08, 0x00, 0x14, 0x9a, 0xea, 0xa7, 0x0c, 0xbf, 0xd8, 0xcb, 0x56, 0x78, 0x1e,
            0xf2, 0xb5, 0xb2, 0xd3, 0xf2, 0x49, 0xc1, 0xb5, 0x71, 0xa2, 0x80, 0x28, 0x00, 0x04, 0xe5, 0x7a, 0x3b, 0xcf,
        ];
        let response: &[u8] = &[
            0x01, 0x01, 0x00, 0x3c, 0x21, 0x12, 0xa4, 0x42, 0xb7, 0xe7, 0xa7, 0x01, 0xbc, 0x34, 0xd6, 0x86, 0xfa, 0x87,
            0xdf, 0xae, 0x80, 0x22, 0x00, 0x0b, 0x74, 0x65, 0x73, 0x74, 0x20, 0x76, 0x65, 0x63, 0x74, 0x6f, 0x72, 0x20,
            0x00, 0x20, 0x00, 0x08, 0x00, 0x01, 0xa1, 0x47, 0xe1, 0x12, 0xa6, 0x43, 0x00, 0x08, 0x00, 0x14, 0x2b, 0x91,
            0xf5, 0x99, 0xfd, 0x9e, 0x90, 0xc3, 0x8c, 0x74, 0x89, 0xf9, 0x2a, 0xf9, 0xba, 0x53, 0xf0, 0x6b, 0xe7, 0xd7,
            0x80, 0x28, 0x00, 0x04, 0xc0, 0x7d, 0x4c, 0x96,
        ];
        assert!(is_stun(request) && is_stun(response));
        let message = Message::parse(request).unwrap();
        assert_eq!(message.kind, BINDING_REQUEST);
        assert!(message.verify_key(PWD), "the request's MESSAGE-INTEGRITY and FINGERPRINT");
        assert_eq!(message.ufrags(), Some((&b"evtj"[..], &b"h6vY"[..])));
        assert!(!message.is_controlling(), "ICE-CONTROLLED");
        let message = Message::parse(response).unwrap();
        assert_eq!(message.kind, BINDING_SUCCESS);
        assert!(message.verify_key(PWD), "the response's");
        assert_eq!(message.xor_mapped_address(), Some("192.0.2.1:32853".parse().unwrap()));
        assert!(!message.verify_key(b"VOkJxbRl1RmTxUk/WvJxBu"), "another pwd");
        for at in [30, 55, 66, 90, 105] {
            let mut changed = request.to_vec();
            changed[at] ^= 1;
            assert!(!Message::parse(&changed).unwrap().verify_key(PWD), "byte {at} changed");
        }
    }

    #[test]
    fn each_message_carries_vks_attributes_in_vks_order_and_size() {
        let pair = key().pair(*b"Ab9+", Look::Vk);
        let id = client_transaction(&key(), &[1; 8], 29_000_000);
        let check = client_check(&pair, &id, &[2; 8], 3, false, Look::Vk);
        assert_eq!(kinds(&check), [ATTR_VK, ATTR_USERNAME, ATTR_NETWORK_INFO, ATTR_ICE_CONTROLLING, ATTR_PRIORITY,
            ATTR_MESSAGE_INTEGRITY, ATTR_FINGERPRINT]);
        assert_eq!(check.len(), 104);
        let opening = client_check(&pair, &id, &[2; 8], 3, true, Look::Vk);
        assert_eq!(kinds(&opening), [ATTR_VK, ATTR_USERNAME, ATTR_NETWORK_INFO, ATTR_ICE_CONTROLLING,
            ATTR_NOMINATION, ATTR_PRIORITY, ATTR_MESSAGE_INTEGRITY, ATTR_FINGERPRINT]);
        assert_eq!(opening.len(), 112);
        let server = server_check(&pair, &drawn_transaction(&[9; 12]), &[3; 8], 2, Look::Vk);
        assert_eq!(kinds(&server), [ATTR_USERNAME, ATTR_NETWORK_INFO, ATTR_ICE_CONTROLLED, ATTR_PRIORITY,
            ATTR_MESSAGE_INTEGRITY, ATTR_FINGERPRINT]);
        assert_eq!(server.len(), 96);
        let reply = answer(&id, "203.0.113.5:40000".parse().unwrap(), &pair.ps);
        assert_eq!(kinds(&reply), [ATTR_XOR_MAPPED_ADDRESS, ATTR_MESSAGE_INTEGRITY, ATTR_FINGERPRINT]);
        assert_eq!(reply.len(), 64);
        let send = send_indication(&drawn_transaction(&[4; 12]), "198.51.100.1:5000".parse().unwrap(), &check);
        assert_eq!(kinds(&send), [ATTR_XOR_PEER_ADDRESS, ATTR_DATA]);
        for packet in [&check, &opening, &server, &reply] {
            assert!(is_stun(packet));
            assert!(packet[8..20].iter().all(|c| B64.contains(c)), "a base64 id");
        }
    }

    #[test]
    fn a_check_verifies_under_its_receivers_pwd_only() {
        let pair = key().pair(*b"wxyz", Look::Vk);
        let check = client_check(&pair, &client_transaction(&key(), &[5; 8], 100), &[1; 8], 1, false, Look::Vk);
        let message = Message::parse(&check).unwrap();
        assert!(message.verify(&pair.ps));
        assert!(!message.verify(&pair.pc));
        assert_eq!(message.ufrags(), Some((pair.s(), &pair.c[..])));
        let mut changed = check.clone();
        changed[30] ^= 1;
        assert!(!Message::parse(&changed).is_some_and(|m| m.verify(&pair.ps)));
        let other = IceKey::of(&[8u8; 32]).pair(*b"wxyz", Look::Vk);
        assert_ne!(other.s(), pair.s());
        assert!(!message.verify(&other.ps));
    }

    #[test]
    fn the_answer_names_the_sender_and_verifies() {
        let pair = key().pair(*b"AAAA", Look::Vk);
        let id = drawn_transaction(&[3; 12]);
        for mapped in ["203.0.113.9:1234", "[2001:db8::1]:443"] {
            let mapped: SocketAddr = mapped.parse().unwrap();
            let reply = answer(&id, mapped, &pair.pc);
            let message = Message::parse(&reply).unwrap();
            assert_eq!(message.kind, BINDING_SUCCESS);
            assert_eq!(message.xor_mapped_address(), Some(mapped));
            assert!(message.verify(&pair.pc));
        }
    }

    #[test]
    fn indications_carry_the_peer_and_the_data() {
        let peer: SocketAddr = "198.51.100.7:3478".parse().unwrap();
        let data = [1u8, 2, 3, 4, 5];
        let id = drawn_transaction(&[6; 12]);
        let send = Message::parse(&send_indication(&id, peer, &data)).map(|m| (m.kind, m.xor_peer_address(),
            m.data().map(<[u8]>::to_vec)));
        assert_eq!(send, Some((SEND_INDICATION, Some(peer), Some(data.to_vec()))));
        let indication = data_indication(&id, peer, &data);
        let message = Message::parse(&indication).unwrap();
        assert_eq!(message.kind, DATA_INDICATION);
        assert_eq!(message.xor_peer_address(), Some(peer));
        assert_eq!(message.data(), Some(&data[..]));
    }

    #[test]
    fn the_tag_reads_back_its_minute_and_only_under_its_key() {
        let now = 29_430_000;
        for made in [now, now - 10, now + 10, now - 11, 0x0100_0005, 0x00ff_fffe] {
            let id = client_transaction(&key(), &[0x5a; 8], made);
            let read = key().slot_of(&id, if made > 0x00ff_0000 && made < 0x0100_ffff { 0x0100_0000 } else { now });
            assert_eq!(read, Some(made));
        }
        let id = client_transaction(&key(), &[0x11; 8], now);
        assert!(fresh(key().slot_of(&id, now + 10).unwrap(), now + 10));
        assert!(!fresh(key().slot_of(&id, now + 11).unwrap(), now + 11));
        // another password reads some other minute: a check made under it is not fresh but by chance (1 in ~800 000)
        assert_ne!(IceKey::of(&[9u8; 32]).slot_of(&id, now), Some(now));
        let mut bad = id;
        bad[11] = b'-';
        assert_eq!(key().slot_of(&bad, now), None);
    }

    #[test]
    fn the_classifier_takes_whole_stun_and_nothing_else() {
        let pair = key().pair(*b"abcd", Look::Vk);
        let check = client_check(&pair, &drawn_transaction(&[1; 12]), &[0; 8], 1, false, Look::Vk);
        assert!(is_stun(&check));
        assert!(!is_stun(&check[..check.len() - 4]), "a length field not the datagram's");
        let mut long = check.clone();
        long.resize(MAX_LEN + 4, 0);
        let length = (long.len() - 20) as u16;
        long[2..4].copy_from_slice(&length.to_be_bytes());
        assert!(!is_stun(&long));
        let mut rtp = check.clone();
        rtp[0] = 0x80;
        assert!(!is_stun(&rtp));
        assert!(!is_stun(&[0u8; 1100]), "a «С сервера» request's length is never one");
    }

    #[test]
    fn a_pair_is_drawn_from_c_and_the_password() {
        let first = key().pair(*b"Q1w2", Look::Vk);
        assert_eq!(first, key().pair(*b"Q1w2", Look::Vk));
        let second = key().pair(*b"Q1w3", Look::Vk);
        assert_ne!(first.s(), second.s());
        assert_ne!(first.ps, second.ps);
        assert_ne!(first.ps, first.pc);
        assert!(first.ps.iter().chain(first.s()).all(|c| B64.contains(c)));
    }

    /// M1: a browser's checks (Teams, Dion) carry USE-CANDIDATE and no VK attribute; Dion's SFU checks without network
    /// info, under a 16-character ufrag; the server tells each look from the check alone.
    #[test]
    fn each_look_is_its_services_form_and_the_server_reads_it_back() {
        let id = drawn_transaction(&[8; 12]);
        let teams = key().pair(*b"Tm00", Look::Teams);
        let check = client_check(&teams, &id, &[2; 8], 1, true, Look::Teams);
        assert_eq!(kinds(&check), [ATTR_USERNAME, ATTR_NETWORK_INFO, ATTR_ICE_CONTROLLING, ATTR_USE_CANDIDATE,
            ATTR_PRIORITY, ATTR_MESSAGE_INTEGRITY, ATTR_FINGERPRINT]);
        assert_eq!(check.len(), 100);
        assert_eq!(Look::of_check(&Message::parse(&check).unwrap()), Look::Teams);
        let dion = key().pair(*b"Dn00", Look::Dion);
        assert_eq!(dion.s().len(), SFU_UFRAG_LEN);
        assert_eq!(dion.s()[..UFRAG_LEN], *key().pair(*b"Dn00", Look::Vk).s(), "one HMAC for both lengths");
        let check = client_check(&dion, &id, &[2; 8], 1, false, Look::Dion);
        assert_eq!(check.len(), 112, "USERNAME S16:C4");
        let message = Message::parse(&check).unwrap();
        assert_eq!(Look::of_check(&message), Look::Dion);
        let (s, c) = message.ufrags().unwrap();
        assert_eq!(key().pair_of(&c.try_into().unwrap(), s), Some(dion));
        let sfu = server_check(&dion, &id, &[3; 8], 1, Look::Dion);
        assert_eq!(kinds(&sfu), [ATTR_USERNAME, ATTR_ICE_CONTROLLED, ATTR_PRIORITY, ATTR_MESSAGE_INTEGRITY,
            ATTR_FINGERPRINT]);
        assert_eq!(sfu.len(), 100);
        assert!(Message::parse(&sfu).unwrap().verify(&dion.pc));
        let vk = client_check(&key().pair(*b"Vk00", Look::Vk), &id, &[2; 8], 1, false, Look::Vk);
        assert_eq!(Look::of_check(&Message::parse(&vk).unwrap()), Look::Vk);
        // a ufrag of another length, or one that is not this password's, names no pair
        assert_eq!(key().pair_of(b"Dn00", &dion.s()[..8]), None);
        assert_eq!(IceKey::of(&[1u8; 32]).pair_of(b"Dn00", dion.s()), None);
    }
}
