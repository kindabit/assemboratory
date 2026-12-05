//! Small SVG helper. Icons come from `icondata`'s Lucide set (ISC).

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use wasm_bindgen::JsCast;

pub const COPY: icondata::Icon = icondata::LuCopy;
pub const CHECK: icondata::Icon = icondata::LuCheck;

pub fn create_svg(document: &web_sys::Document, icon: icondata::Icon) -> web_sys::Element {
    let svg = document
        .create_element_ns(Some("http://www.w3.org/2000/svg"), "svg")
        .unwrap_or_else(|_| document.create_element("svg").expect("svg element"));
    let _ = svg.set_attribute("viewBox", icon.view_box.unwrap_or("0 0 24 24"));
    let _ = svg.set_attribute("width", icon.width.unwrap_or("16"));
    let _ = svg.set_attribute("height", icon.height.unwrap_or("16"));
    let _ = svg.set_attribute("fill", icon.fill.unwrap_or("none"));
    let _ = svg.set_attribute("stroke", icon.stroke.unwrap_or("currentColor"));
    let _ = svg.set_attribute("stroke-width", icon.stroke_width.unwrap_or("2"));
    let _ = svg.set_attribute("stroke-linecap", icon.stroke_linecap.unwrap_or("round"));
    let _ = svg.set_attribute("stroke-linejoin", icon.stroke_linejoin.unwrap_or("round"));
    if let Some(element) = svg.dyn_ref::<web_sys::Element>() {
        element.set_inner_html(icon.data);
    }
    svg
}
