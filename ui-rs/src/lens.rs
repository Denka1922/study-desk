//! The glass rim of the menu: an SVG filter that bends what is behind the menu's edges, like a lens.
//! The menu's `backdrop-filter` points at it (style.css, `#sd-lens`). Chromium only, which covers the
//! Android app and the desktop programs.

use leptos::prelude::*;
use wasm_bindgen::{closure::Closure, JsCast};

/// Width of the bending band along each edge, in px.
const BAND: f64 = 22.0;

/// The displacement map: red moves pixels sideways, green up and down, 128 leaves them where they are.
fn map(w: u32, h: u32) -> String {
    let ramp = |id: &str, len: u32, x2: u8, y2: u8, red: bool| {
        let f = (BAND / f64::from(len.max(1))).min(0.5);
        let stops: String = [
            (0.0, 255),
            (f * 0.25, 196),
            (f * 0.5, 156),
            (f, 128),
            (1.0 - f, 128),
            (1.0 - f * 0.5, 100),
            (1.0 - f * 0.25, 60),
            (1.0, 0),
        ]
        .iter()
        .map(|(at, v)| {
            let (r, g) = if red { (*v, 0) } else { (0, *v) };
            format!("<stop offset='{at:.4}' stop-color='rgb({r},{g},0)'/>")
        })
        .collect();
        format!("<linearGradient id='{id}' x1='0' y1='0' x2='{x2}' y2='{y2}'>{stops}</linearGradient>")
    };
    let rect = |fill: &str, extra: &str| format!("<rect width='{w}' height='{h}' fill='{fill}'{extra}/>");
    format!(
        "<svg xmlns='http://www.w3.org/2000/svg' width='{w}' height='{h}'><defs>{}{}</defs>{}{}{}</svg>",
        ramp("x", w, 1, 0, true),
        ramp("y", h, 0, 1, false),
        rect("#000", ""),
        rect("url(#x)", ""),
        rect("url(#y)", " style='mix-blend-mode:screen'"),
    )
}

/// The filter for a menu of this size, as markup for a hidden element on the page.
pub fn filter(w: u32, h: u32) -> String {
    // inside a data: address and a double-quoted attribute; `%` goes first
    let map = map(w, h).replace('%', "%25").replace('#', "%23").replace('<', "%3C").replace('>', "%3E");
    format!(
        "<svg width='0' height='0'><filter id='sd-lens' x='0' y='0' width='{w}' height='{h}' filterUnits='userSpaceOnUse' color-interpolation-filters='sRGB'>\
         <feGaussianBlur in='SourceGraphic' stdDeviation='2.2' result='soft'/>\
         <feImage href=\"data:image/svg+xml,{map}\" x='0' y='0' width='{w}' height='{h}' result='map'/>\
         <feDisplacementMap in='soft' in2='map' scale='44' xChannelSelector='R' yChannelSelector='G'/>\
         </filter></svg>"
    )
}

/// Keeps the filter the size of the menu.
pub fn watch(menu: NodeRef<leptos::html::Nav>) -> RwSignal<String> {
    let markup = RwSignal::new(String::new());
    menu.on_load(move |el| {
        let measured = el.clone();
        let size = StoredValue::new((0, 0));
        let changed = Closure::<dyn FnMut()>::new(move || {
            let now = (measured.offset_width().max(0) as u32, measured.offset_height().max(0) as u32);
            if now != size.get_value() {
                size.set_value(now);
                markup.set(filter(now.0, now.1));
            }
        });
        if let Ok(observer) = web_sys::ResizeObserver::new(changed.as_ref().unchecked_ref()) {
            observer.observe(&el);
        }
        // lives as long as the page, like the menu
        changed.forget();
    });
    markup
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filter_fits_the_menu_and_its_map_is_a_safe_address() {
        let f = filter(366, 56);
        assert!(f.contains("id='sd-lens'") && f.contains("width='366' height='56'"));
        let data = f.split("data:image/svg+xml,").nth(1).unwrap().split('"').next().unwrap();
        assert!(!data.contains('#') && !data.contains('<') && !data.contains('>'));
        // neutral grey in the middle, and a band that never passes the middle of a thin menu
        assert!(map(366, 30).contains("offset='0.5000'"));
    }
}
