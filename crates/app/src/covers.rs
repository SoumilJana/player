//! Cover art: read from the cover cache on disk, or fetched (and saved there) on a short-lived thread; decoded and
//! shrunk to display size there, then shown on the UI thread. Only the cover of the song playing is kept in memory
//! (rule B1).

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use image::imageops::FilterType;
use mote_core::store::covers::CoverCache;
use slint::{Rgba8Pixel, SharedPixelBuffer};

/// The covers kept on disk (3b.4), shared by every profile.
pub fn cache() -> &'static CoverCache {
    static CACHE: OnceLock<CoverCache> = OnceLock::new();
    CACHE.get_or_init(CoverCache::open_default)
}

/// The size covers are kept at: the now-playing page shows them at up to 320 px.
const SIZE: u32 = 320;

/// Bumped for each cover asked for, so a slow one that arrives late is dropped.
static LATEST: AtomicU64 = AtomicU64::new(0);

/// Asks YouTube's image server for a bigger picture than the search results' thumbnails: their URLs end in a size,
/// such as `=w120-h120-l90-rj`.
pub fn bigger(url: &str) -> String {
    if let Some((base, size)) = url.rsplit_once('=')
        && size.starts_with('w')
        && size.contains("-h")
    {
        return format!("{base}=w544-h544-l90-rj");
    }
    url.to_owned()
}

/// Fetches `url` and hands the decoded cover to `show` on the UI thread. A newer call cancels an older one.
pub fn load(
    url: String,
    show: impl FnOnce(Option<SharedPixelBuffer<Rgba8Pixel>>) + Send + 'static,
) {
    let id = LATEST.fetch_add(1, Ordering::Relaxed) + 1;
    let spawned = std::thread::Builder::new()
        .name("cover".into())
        .spawn(move || {
            let pixels = fetch(&url);
            if LATEST.load(Ordering::Relaxed) == id {
                let _ = slint::invoke_from_event_loop(move || {
                    if LATEST.load(Ordering::Relaxed) == id {
                        show(pixels);
                    }
                });
            }
        });
    if let Err(e) = spawned {
        eprintln!("[cover] {e}");
    }
}

/// Forgets any cover on its way.
pub fn cancel() {
    LATEST.fetch_add(1, Ordering::Relaxed);
}

fn fetch(url: &str) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let bytes = match cache().get(url) {
        Some(b) => b,
        None => {
            let b = download(url)?;
            // Only pictures that decode are kept.
            image::guess_format(&b).ok()?;
            cache().put(url, &b);
            b
        }
    };
    let img = image::load_from_memory(&bytes).ok()?;
    let img = img
        .resize_to_fill(SIZE, SIZE, FilterType::Triangle)
        .to_rgba8();
    Some(SharedPixelBuffer::clone_from_slice(
        img.as_raw(),
        img.width(),
        img.height(),
    ))
}

fn download(url: &str) -> Option<Vec<u8>> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .ok()?;
    let bytes = client
        .get(url)
        .send()
        .ok()?
        .error_for_status()
        .ok()?
        .bytes()
        .ok()?;
    Some(bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::bigger;

    #[test]
    fn asks_for_bigger_thumbnails() {
        assert_eq!(
            bigger("https://lh3.googleusercontent.com/abc=w120-h120-l90-rj"),
            "https://lh3.googleusercontent.com/abc=w544-h544-l90-rj"
        );
        assert_eq!(
            bigger("https://i.ytimg.com/vi/x/hqdefault.jpg"),
            "https://i.ytimg.com/vi/x/hqdefault.jpg"
        );
    }
}
