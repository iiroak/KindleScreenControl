// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).
//! Shared capture and lossless updates for the three live viewer scales.
//! No background worker: the SSE readers drive polling while connected.
use crate::delta;
use crate::fb::{self, FrameOptions, RawFrame};
use std::io;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct LiveScreen {
    sample: Mutex<Option<Sample>>,
    wake: Condvar,
    views: [Mutex<Option<View>>; 3],
}

struct Sample {
    read_at: Instant,
    active_at: Instant,
    rotation: u32,
    frame: Arc<RawFrame>,
}

fn interval(idle: Duration) -> Duration {
    Duration::from_millis(match idle.as_secs() {
        0..=1 => 120,
        2..=4 => 250,
        5..=14 => 500,
        _ => 1000,
    })
}

impl LiveScreen {
    // Capture under one lock. Encoding and socket writes never hold it.
    fn read<'a>(&self, slot: &'a mut Option<Sample>, device: &str) -> io::Result<&'a Sample> {
        let (info, frame) = fb::capture_gray_frame(device, false)?;
        let now = Instant::now();
        if let Some(old) = slot.as_mut().filter(|s| s.frame.hash == frame.hash) {
            old.read_at = now;
        } else {
            *slot = Some(Sample {
                read_at: now,
                active_at: now,
                rotation: info.rotate,
                frame: Arc::new(frame),
            });
            self.wake.notify_all();
        }
        Ok(slot.as_ref().unwrap())
    }

    // Each tab wakes at the same deadline. The first one reads, the others
    // consume that sample, even if an input request observed the change first.
    #[allow(dead_code)]
    pub fn poll(&self, device: &str, last: &str) -> io::Result<String> {
        loop {
            if let Some(hash) = self.poll_with_wake(device, last, || false)? {
                return Ok(hash);
            }
        }
    }

    pub fn poll_with_wake(
        &self,
        device: &str,
        last: &str,
        should_wake: impl Fn() -> bool,
    ) -> io::Result<Option<String>> {
        if should_wake() {
            return Ok(None);
        }
        let mut slot = self.sample.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(sample) = slot.as_ref() {
            let delay = interval(sample.active_at.elapsed());
            let age = sample.read_at.elapsed();
            if age < delay && last == sample.frame.hash {
                let observed = sample.read_at;
                let (guard, _) = self
                    .wake
                    .wait_timeout_while(slot, delay - age, |s| {
                        !should_wake() && s.as_ref().is_some_and(|s| s.read_at == observed)
                    })
                    .unwrap_or_else(|e| e.into_inner());
                slot = guard;
                if should_wake() {
                    return Ok(None);
                }
                if let Some(new) = slot.as_ref() {
                    if new.read_at != observed {
                        return Ok(Some(new.frame.hash.clone()));
                    }
                }
            } else if age < delay && (!last.is_empty() || age < Duration::from_millis(120)) {
                return Ok(Some(sample.frame.hash.clone()));
            }
        }
        Ok(Some(self.read(&mut slot, device)?.frame.hash.clone()))
    }

    pub fn notify_observers(&self) {
        let _slot = self.sample.lock().unwrap_or_else(|e| e.into_inner());
        self.wake.notify_all();
    }

    pub fn activity(&self) {
        let mut slot = self.sample.lock().unwrap_or_else(|e| e.into_inner());
        *slot = None;
        self.wake.notify_all();
    }

    pub fn snapshot(&self, device: &str, max_age: Duration) -> io::Result<(u32, Arc<RawFrame>)> {
        let mut slot = self.sample.lock().unwrap_or_else(|e| e.into_inner());
        let sample = match slot.as_ref() {
            Some(s) if s.read_at.elapsed() < max_age => s,
            _ => self.read(&mut slot, device)?,
        };
        Ok((sample.rotation, sample.frame.clone()))
    }

    // Limit retained images to the viewer's fixed scales. Arbitrary API
    // variants still use the ordinary, uncached screenshot path.
    pub fn scale_index(scale: f32) -> Option<usize> {
        [1.0, 0.75, 0.5].iter().position(|&s| s == scale)
    }

    pub fn render(
        &self,
        index: usize,
        frame: Arc<RawFrame>,
        opts: &FrameOptions,
        etag: &str,
        base: Option<&str>,
    ) -> io::Result<Encoded> {
        let mut slot = self.views[index].lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_none_or(|v| v.etag != etag) {
            let mut view = View::new(frame, opts, etag);
            if let Some(old) = slot.as_ref() {
                view.patch = view.diff(old)?;
            }
            *slot = Some(view);
        }
        slot.as_mut().unwrap().encode(base)
    }
}

struct View {
    etag: String,
    pixels: Arc<RawFrame>,
    white: bool,
    full: Option<Arc<Vec<u8>>>,
    patch: Option<Patch>,
}

struct Patch {
    etag: String,
    hash: String,
    rect: Option<String>,
    png: Arc<Vec<u8>>,
}

pub struct Encoded {
    pub width: u32,
    pub height: u32,
    pub white: bool,
    pub png: Arc<Vec<u8>>,
    pub patch: Option<(String, Option<String>)>,
}

impl View {
    fn new(frame: Arc<RawFrame>, opts: &FrameOptions, etag: &str) -> Self {
        let white = frame.gray.iter().all(|&p| p == 255);
        let pixels = if opts.scale == 1.0 && opts.rotate.unwrap_or(0) == 0 {
            frame
        } else {
            let (gray, width, height) =
                fb::transform_gray(&frame.gray, frame.width, frame.height, opts);
            Arc::new(RawFrame {
                gray,
                width,
                height,
                hash: frame.hash.clone(),
            })
        };
        Self {
            etag: etag.into(),
            pixels,
            white,
            full: None,
            patch: None,
        }
    }

    fn diff(&self, old: &Self) -> io::Result<Option<Patch>> {
        let p = &self.pixels;
        if (p.width, p.height) != (old.pixels.width, old.pixels.height) {
            return Ok(None);
        }
        let (rect, png) = match delta::changed_bounds(&old.pixels.gray, &p.gray, p.width, p.height)
        {
            // A change in native pixels can disappear when downscaling.
            None => (None, Vec::new()),
            // Avoid a second large allocation for page turns.
            Some((_, _, w, h)) if w * h > p.width * p.height / 2 => return Ok(None),
            Some(rect @ (x, y, w, h)) => {
                let bytes = delta::extract(&p.gray, p.width, rect);
                (
                    Some(format!("{x},{y},{w},{h}")),
                    fb::encode_png_gray(&bytes, w, h)?,
                )
            }
        };
        Ok(Some(Patch {
            etag: old.etag.clone(),
            hash: old.pixels.hash.clone(),
            rect,
            png: Arc::new(png),
        }))
    }

    fn encode(&mut self, base: Option<&str>) -> io::Result<Encoded> {
        let p = &self.pixels;
        let (png, patch) = if let Some(delta) = self
            .patch
            .as_ref()
            .filter(|d| Some(d.etag.as_str()) == base)
        {
            (
                delta.png.clone(),
                Some((delta.hash.clone(), delta.rect.clone())),
            )
        } else {
            if self.full.is_none() {
                self.full = Some(Arc::new(fb::encode_png_gray(&p.gray, p.width, p.height)?));
            }
            (self.full.as_ref().unwrap().clone(), None)
        };
        Ok(Encoded {
            width: p.width,
            height: p.height,
            white: self.white,
            png,
            patch,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn polling_backs_off_on_a_static_page() {
        for (seconds, ms) in [(0, 120), (2, 250), (5, 500), (15, 1000), (3600, 1000)] {
            assert_eq!(
                interval(Duration::from_secs(seconds)),
                Duration::from_millis(ms)
            );
        }
    }

    #[test]
    fn viewers_share_compressed_bytes_even_when_a_new_tab_requests_full_first() {
        let screen = LiveScreen::default();
        let options = FrameOptions::default();
        let render = |value, hash: &str, base| {
            let mut gray = vec![0; 64];
            gray[17] = value;
            let frame = Arc::new(RawFrame {
                width: 8,
                height: 8,
                hash: hash.into(),
                gray,
            });
            screen.render(0, frame, &options, hash, base).unwrap()
        };
        render(0, "a", None);
        let full = render(1, "b", None);
        let patch = render(1, "b", Some("a"));
        assert_eq!(patch.patch, Some(("a".into(), Some("1,2,1,1".into()))));
        assert!(!Arc::ptr_eq(&full.png, &patch.png));
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| {
                    assert!(Arc::ptr_eq(&render(1, "b", Some("a")).png, &patch.png));
                    assert!(Arc::ptr_eq(&render(1, "b", Some("stale")).png, &full.png));
                });
            }
        });
    }
}
