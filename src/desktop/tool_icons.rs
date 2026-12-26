// Built-in symbols use the same paths and stroke weight as Koala.
pub fn icon(id: &str, dark: bool) -> Option<&'static [u8]> {
    macro_rules! symbol {
 ($shape:literal)=>{{
 macro_rules! ink {($color:literal)=>{concat!(r#"<svg width="24" height="24" xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" stroke=""#,$color,r#"">"#,$shape,"</svg>").as_bytes()};}
 if dark {ink!("#101010")}else{ink!("#ffffff")}
 }};
 }
    Some(match id {
        "save_page" => symbol!(r#"<path d="m7 7-5 5 5 5m10-10 5 5-5 5m-4-13-2 16"/>"#),
        "code" => symbol!(
            r#"<rect x="2" y="4" width="20" height="16" rx="3"/><path d="m6 9 3 3-3 3m6 0h5"/>"#
        ),
        "fab_lab" => symbol!(
            r#"<path d="M9 3h6m-5 0v6L4 18a2 2 0 0 0 1.7 3h12.6a2 2 0 0 0 1.7-3l-6-9V3M7 14h10"/><path d="M10 17h.1m3 1h.1"/>"#
        ),
        "search_engine" => {
            symbol!(r#"<circle cx="10" cy="10" r="6.5"/><path d="m15 15 5.5 5.5"/>"#)
        }
        "search" => symbol!(
            r#"<circle cx="10" cy="10" r="7"/><path d="M3 10h14m-7-7c-4 4-4 10 0 14m0-14c4 4 4 10 0 14m5-2 6 6"/>"#
        ),
        "hyper_web_crawler" => symbol!(
            r#"<circle cx="12" cy="5" r="2.5"/><rect x="2" y="16" width="6" height="5" rx="1.5"/><rect x="16" y="16" width="6" height="5" rx="1.5"/><path d="M12 7.5V11M5 16v-5h14v5"/>"#
        ),
        "open_page" | "research_browser" => symbol!(
            r#"<circle cx="12" cy="12" r="9"/><ellipse cx="12" cy="12" rx="4" ry="9"/><path d="M3 12h18"/>"#
        ),
        "computer" => symbol!(
            r#"<rect x="2" y="3" width="20" height="14" rx="2"/><path d="M12 17v4m-5 0h10M9 7l5 3-5 3z"/>"#
        ),
        "research_plan" | "read_sources" => symbol!(
            r#"<path d="M12 6c-3-2-6-2-9-1v14c3-1 6-1 9 1 3-2 6-2 9-1V5c-3-1-6-1-9 1Zm0 0v14"/>"#
        ),
        "census_reader" | "document" => {
            symbol!(r#"<path d="M5 3h9l5 5v13H5zM14 3v6h5M8 13h8m-8 4h6"/>"#)
        }
        "email_processor" => symbol!(
            r#"<rect x="2.5" y="5" width="19" height="14" rx="2"/><path d="m3 6 9 7 9-7"/>"#
        ),
        _ => return None,
    })
}
