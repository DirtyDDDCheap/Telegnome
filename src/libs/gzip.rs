//! Telegram packs its SVG and Lottie files with gzip.

use std::io;

use relm4::gtk::prelude::*;
use relm4::gtk::{gio, glib};

/// A small file can unpack to one that fills the memory.
const MAX_BYTES: usize = 32 * 1024 * 1024;

pub fn is_packed(start: &[u8]) -> bool {
    start.starts_with(&[0x1f, 0x8b])
}

pub fn unpack(path: &str) -> io::Result<Vec<u8>> {
    let packed = std::fs::read(path)?;
    let stream = gio::ConverterInputStream::new(
        &gio::MemoryInputStream::from_bytes(&glib::Bytes::from_owned(packed)),
        &gio::ZlibDecompressor::new(gio::ZlibCompressorFormat::Gzip),
    );
    let mut data = Vec::new();
    loop {
        let part = stream
            .read_bytes(64 * 1024, gio::Cancellable::NONE)
            .map_err(io::Error::other)?;
        if part.is_empty() {
            return Ok(data);
        }
        data.extend_from_slice(&part);
        if data.len() > MAX_BYTES {
            return Err(io::Error::other("too large"));
        }
    }
}
