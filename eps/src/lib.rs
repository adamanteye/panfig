//! interpret a single EPS figure inside a separate, lazily loaded Typst plugin.
#![cfg(target_arch = "wasm32")]

use pscat::{bbox, Interp, Limits, SvgText, TrackingAllocator};

wasm_minimal_protocol::initiate_protocol!();

#[global_allocator]
static ALLOC: TrackingAllocator = TrackingAllocator;

/// convert raw PostScript bytes, including binary EPS wrappers, into a standalone SVG.
#[wasm_minimal_protocol::wasm_func]
pub fn read_eps(data: &[u8], mode: &[u8]) -> Result<Vec<u8>, String> {
    // EPS requires a bounding box. the page origin may be outside the artwork.
    let page = bbox::page_box(data, false)
        .map_err(|e| format!("invalid EPS: {e}"))?
        .ok_or("expected an EPSF header and %%BoundingBox")?;
    // the interpreter allocates a raster surface even when recording vectors.
    // bound the initial page before allocation and any later setpagedevice calls.
    const PIXELS: u64 = 16 * 1024 * 1024;
    if u64::from(page.width) * u64::from(page.height) > PIXELS {
        return Err("EPS bounding box exceeds the page pixel limit".into());
    }
    let mut ps = Interp::with_page(page.width, page.height).ok_or("invalid EPS page")?;
    ps.set_max_page_pixels(Some(PIXELS));
    ps.gfx_mut().set_page_origin(page.llx, page.lly);
    ps.set_transparent_background();
    // PostScript programs can loop and allocate. wasm has no wall clock.
    let limits = Limits::none().with_max_steps(5_000_000).with_max_memory(128 << 20);
    ps.set_limits(limits).map_err(|e| e.to_string())?;
    ps.enable_svg();
    // linked images need self-contained glyphs even on hosts without the fonts.
    if mode == b"text" {
        ps.set_svg_text(SvgText::Text);
    }
    ps.run_source(data)
        .map_err(|e| format!("EPS: {}", ps.error_report(&e)))?;
    // accepting a multipage program here would silently discard later pages.
    if ps.page_count() != 1 {
        return Err("expected a single EPS page".into());
    }
    let svg = ps
        .svg_pages()
        .and_then(|mut pages| pages.pop())
        .ok_or("missing EPS page")?;
    Ok(svg.into_bytes())
}
