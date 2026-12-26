// Keep a reader's history as references to existing, scope-checked tool results.
// No second network request, executable page content or extra copy of the text.
use super::*;
use serde_json::Value;
use widgets::*;

fn entry(event: &Value) -> Option<&Value> {
    let result = &event["result"];
    if event["action"]["tool"] != "open_page"
        || !event["error"].is_null()
        || !result["error"].is_null()
        || result["text"].as_str()?.trim().is_empty()
        || services::public_url(result["url"].as_str()?).is_err()
    {
        return None;
    }
    Some(result)
}
impl Chat {
    pub fn track_source(&mut self, event: &Value) -> bool {
        if self.archived || entry(event).is_none() {
            return false;
        }
        self.sources_open.push(self.events.len());
        true
    }
    pub fn source_at(&self, position: usize) -> Option<&Value> {
        if self.archived {
            return None;
        }
        entry(self.events.get(*self.sources_open.get(position)?)?)
    }
}
impl Desktop {
    pub fn open_source(&mut self, position: Option<usize>) -> bool {
        let Some(chat) = self.data.chat() else {
            return false;
        };
        let Some(index) = position.or_else(|| chat.sources_open.len().checked_sub(1)) else {
            return false;
        };
        if chat.source_at(index).is_none()
            || self.panel.closed_previews.contains(&chat.id)
            || self.panel.assistance.contains_key(&chat.id)
        {
            return false;
        }
        let count = chat.sources_open.len();
        self.platform.reset_browser();
        self.go(View::Workspace);
        self.remember_task(browser_pages::Selection::Reader { index, count });
        self.put("source_index", index.to_string());
        true
    }
    pub fn source_index(&self) -> Option<usize> {
        if self.view != View::Workspace
            || self.platform.browsing
            || self.panel.assistance.contains_key(&self.data.current)
        {
            return None;
        }
        let i = self.get("source_index").parse::<usize>().ok()?;
        self.data.chat()?.source_at(i)?;
        Some(i)
    }
}

impl Desktop {
    pub fn source_reader(
        &self,
        panel: Div,
        picker: Option<Div>,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(chat) = self.data.chat() else {
            return panel;
        };
        let Some(source) = chat.source_at(index) else {
            return panel;
        };
        let text = source["text"].as_str().unwrap_or_default();
        let url = source["url"].as_str().unwrap_or_default();
        let title = source["title"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(url);
        let nav = row()
            .flex_none()
            .gap(px(2.))
            .my(px(6.))
            .child(self.page_nav_button(
                "Back",
                Mark::Back,
                index.checked_sub(1).map(SourcePage),
                cx,
            ))
            .child(self.page_nav_button(
                "Forward",
                Mark::Forward,
                (index + 1 < chat.sources_open.len()).then_some(SourcePage(index + 1)),
                cx,
            ))
            .child(
                self.hit("Open website", VisitSource(index), cx)
                    .min_w_0()
                    .flex_1()
                    .border_1()
                    .border_color(self.control_line())
                    .h(px(34.))
                    .gap(px(6.))
                    .px(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.))
                            .child(url.to_owned()),
                    )
                    .child(space())
                    .child(self.mark(Mark::Forward, 16.)),
            );
        let mut content = col()
            .flex_none()
            .gap(px(14.))
            .p(px(16.))
            .child(
                bold(title.to_owned())
                    .text_size(px(21.))
                    .line_height(px(26.)),
            )
            .child(
                div()
                    .text_size(px(15.))
                    .line_height(px(24.))
                    .child(text.to_owned()),
            );
        for link in source["links"].as_array().into_iter().flatten().take(24) {
            if let Some(address) = link["url"]
                .as_str()
                .filter(|v| services::public_url(v).is_ok())
            {
                let label = link["title"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(address);
                content = content.child(
                    self.hit(label.to_owned(), LinkAddress(address.to_owned()), cx)
                        .text_color(self.link())
                        .min_h(px(26.))
                        .child(div().min_w_0().child(label.to_owned())),
                );
            }
        }
        panel
            .children(picker.map(|d| d.flex_none().w_full()))
            .child(
                row()
                    .flex_none()
                    .gap(px(6.))
                    .child(
                        self.link_button("Copy", Copy(text.to_owned()), cx)
                            .flex_none(),
                    )
                    .child(space())
                    .child(self.close_page_button(cx)),
            )
            .child(nav)
            .child(
                col()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        col()
                            .id("source-reader")
                            .when(!self.panel.behind_dialog, |d| {
                                d.role(Role::Document).aria_label(title.to_owned())
                            })
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .bg(self.surface())
                            .border_1()
                            .border_color(self.line())
                            .track_scroll(&self.panel.page_scroll)
                            .overflow_y_scroll()
                            .child(content),
                    )
                    .child(self.scrollbar(&self.panel.page_scroll, cx)),
            )
    }
}
