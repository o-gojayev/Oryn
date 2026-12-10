use anyhow::{anyhow, Result};
use std::cell::{Cell, RefCell};
use std::io::{self, Read};

pub(crate) const MAX_EXTRACT_ENTRIES: usize = 50_000;
pub(crate) const MAX_TOTAL_EXTRACT_BYTES: u64 = 5 * 1024 * 1024 * 1024;
pub(crate) const MAX_SINGLE_ENTRY_BYTES: u64 = 2 * 1024 * 1024 * 1024;
pub(crate) const MAX_LINK_BYTES: u64 = 4096;
const MAX_RATIO: u64 = 1_000;
const RATIO_FLOOR: u64 = 256 * 1024 * 1024;
const MAX_HEADER_BYTES: u64 = 1024 * 1024;

#[derive(Debug)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Cancelled")
    }
}

impl std::error::Error for Cancelled {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stop {
    Cancelled,
    TooBig,
    TooMany,
    Damaged,
}

pub(crate) struct Guard<'a> {
    limit: u64,
    written: Cell<u64>,
    header_end: Cell<u64>,
    entries: Cell<usize>,
    stop: Cell<Option<Stop>>,
    damage: RefCell<String>,
    cancelled: &'a dyn Fn() -> bool,
}

impl<'a> Guard<'a> {
    pub(crate) fn new(archive_len: u64, cancelled: &'a dyn Fn() -> bool) -> Self {
        let by_ratio = archive_len.saturating_mul(MAX_RATIO).max(RATIO_FLOOR);
        Self {
            limit: by_ratio.min(MAX_TOTAL_EXTRACT_BYTES),
            written: Cell::new(0),
            header_end: Cell::new(u64::MAX),
            entries: Cell::new(0),
            stop: Cell::new(None),
            damage: RefCell::new(String::new()),
            cancelled,
        }
    }

    pub(crate) fn headers_only(&self, stored: u64) {
        self.header_end.set(
            self.written
                .get()
                .saturating_add(stored)
                .saturating_add(MAX_HEADER_BYTES),
        );
    }

    pub(crate) fn expect(&self, entries: usize) -> Result<()> {
        if entries > MAX_EXTRACT_ENTRIES {
            self.stop.set(Some(Stop::TooMany));
        }
        self.check()
    }

    pub(crate) fn any_size(&self) {
        self.header_end.set(u64::MAX);
    }

    pub(crate) fn entry(&self) -> Result<()> {
        self.entries.set(self.entries.get() + 1);
        if self.entries.get() > MAX_EXTRACT_ENTRIES {
            self.stop.set(Some(Stop::TooMany));
        }
        self.check()
    }

    pub(crate) fn check(&self) -> Result<()> {
        if self.stop.get().is_none() && (self.cancelled)() {
            self.stop.set(Some(Stop::Cancelled));
        }
        match self.stop.get() {
            None => Ok(()),
            Some(Stop::Cancelled) => Err(anyhow!(Cancelled)),
            Some(Stop::TooMany) => Err(anyhow!(
                "Stopped: the archive holds more than {MAX_EXTRACT_ENTRIES} items"
            )),
            Some(Stop::Damaged) => Err(anyhow!(
                "Stopped: the archive is damaged ({})",
                self.damage.borrow()
            )),
            Some(Stop::TooBig) => Err(anyhow!(
                "Stopped: the archive unpacks to more than {}, too much for its size",
                crate::format::fmt_size(Some(self.limit))
            )),
        }
    }

    pub(crate) fn read<R: Read>(&self, inner: R) -> Metered<'_, 'a, R> {
        Metered {
            guard: self,
            inner,
            stream: false,
        }
    }

    pub(crate) fn stream<R: Read>(&self, inner: R) -> Metered<'_, 'a, R> {
        Metered {
            guard: self,
            inner,
            stream: true,
        }
    }
}

pub(crate) struct Metered<'g, 'a, R> {
    guard: &'g Guard<'a>,
    inner: R,
    stream: bool,
}

impl<R: Read> Read for Metered<'_, '_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let guard = self.guard;
        if let Err(e) = guard.check() {
            return Err(io::Error::other(e.to_string()));
        }
        let n = self.inner.read(buf).inspect_err(|e| {
            if self.stream && guard.stop.get().is_none() {
                *guard.damage.borrow_mut() = e.to_string();
                guard.stop.set(Some(Stop::Damaged));
            }
        })?;
        let total = guard.written.get() + n as u64;
        guard.written.set(total);
        if total > guard.header_end.get() && guard.stop.get().is_none() {
            *guard.damage.borrow_mut() = "an item header is too large".into();
            guard.stop.set(Some(Stop::Damaged));
            return Err(io::Error::other("an item header is too large"));
        }
        if total > guard.limit {
            guard.stop.set(Some(Stop::TooBig));
            return Err(io::Error::other("the archive unpacks to too much"));
        }
        Ok(n)
    }
}

pub(crate) struct Stoppable<'a, R> {
    inner: R,
    cancelled: &'a dyn Fn() -> bool,
}

impl<'a, R> Stoppable<'a, R> {
    pub(crate) fn new(inner: R, cancelled: &'a dyn Fn() -> bool) -> Self {
        Self { inner, cancelled }
    }
}

impl<R: Read> Read for Stoppable<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if (self.cancelled)() {
            return Err(io::Error::other(Cancelled));
        }
        self.inner.read(buf)
    }
}

pub(crate) struct Exact<R> {
    inner: R,
    left: u64,
}

impl<R: Read> Exact<R> {
    pub(crate) fn new(inner: R, size: u64) -> Self {
        Self { inner, left: size }
    }
}

impl<R: Read> Read for Exact<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        if n == 0 && self.left > 0 && !buf.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the archive ends inside this item",
            ));
        }
        self.left = self.left.saturating_sub(n as u64);
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_limit_follows_the_archive_size_between_a_floor_and_a_cap() {
        let never = || false;
        assert_eq!(Guard::new(1, &never).limit, RATIO_FLOOR);
        assert_eq!(Guard::new(1 << 20, &never).limit, 1000 << 20);
        assert_eq!(Guard::new(u64::MAX, &never).limit, MAX_TOTAL_EXTRACT_BYTES);
    }

    #[test]
    fn reading_past_the_limit_stops_with_a_plain_reason() {
        let never = || false;
        let guard = Guard::new(0, &never);
        let mut sink = Vec::new();
        let err = io::copy(&mut guard.read(io::repeat(0)), &mut sink).unwrap_err();
        assert!(err.to_string().contains("too much"), "{err}");
        let err = guard.check().unwrap_err().to_string();
        assert_eq!(
            err,
            "Stopped: the archive unpacks to more than 256.0 MB, too much for its size"
        );
    }

    #[test]
    fn a_cancel_stops_the_next_read_and_the_next_check() {
        let yes = || true;
        let guard = Guard::new(0, &yes);
        let err = guard.read(&b"abc"[..]).read(&mut [0; 3]).unwrap_err();
        assert_eq!(err.to_string(), "Cancelled");
        assert!(guard.check().unwrap_err().is::<Cancelled>());
    }

    #[test]
    fn a_read_error_inside_a_stream_marks_the_archive_damaged() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("bad block"))
            }
        }
        let never = || false;
        let guard = Guard::new(0, &never);
        assert!(guard.read(Broken).read(&mut [0; 4]).is_err());
        guard.check().unwrap();
        assert!(guard.stream(Broken).read(&mut [0; 4]).is_err());
        let err = guard.check().unwrap_err().to_string();
        assert_eq!(err, "Stopped: the archive is damaged (bad block)");
    }

    #[test]
    fn too_many_entries_stop_the_extraction() {
        let never = || false;
        let guard = Guard::new(0, &never);
        for _ in 0..MAX_EXTRACT_ENTRIES {
            guard.entry().unwrap();
        }
        let err = guard.entry().unwrap_err().to_string();
        assert_eq!(err, "Stopped: the archive holds more than 50000 items");
    }
}
