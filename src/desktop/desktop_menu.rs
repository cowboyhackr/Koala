use super::*;

gpui::actions!(
    koala_menu,
    [
        AboutDesktop,
        HideDesktop,
        HideOthers,
        ShowOthers,
        CloseWindow,
        SaveRunSummary,
        UndoEdit,
        RedoEdit,
        CutEdit,
        CopyEdit,
        PasteEdit,
        SelectEverything,
        Characters,
        ClearTerminalOutput,
        RefreshView,
        ActualSize,
        ZoomIn,
        ZoomOut,
        Fullscreen,
        Minimize,
        ZoomWindow,
        BringForward
    ]
);

pub fn install(cx: &mut App) {
    macro_rules! shortcut {
        ($key:literal,$action:expr) => {
            KeyBinding::new(
                if cfg!(target_os = "macos") {
                    concat!("cmd-", $key)
                } else {
                    concat!("ctrl-", $key)
                },
                $action,
                None,
            )
        };
    }
    cx.bind_keys([
        shortcut!(",", SettingsWindow),
        shortcut!("k", NewConversation),
        shortcut!("q", QuitApp),
        shortcut!("w", CloseWindow),
        shortcut!("z", UndoEdit),
        shortcut!("shift-z", RedoEdit),
        shortcut!("x", CutEdit),
        shortcut!("c", CopyEdit),
        shortcut!("v", PasteEdit),
        shortcut!("a", SelectEverything),
        shortcut!("r", RefreshView),
        shortcut!("shift-k", ClearTerminalOutput),
        shortcut!("0", ActualSize),
        shortcut!("=", ZoomIn),
        shortcut!("-", ZoomOut),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-h", HideDesktop, None),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-alt-h", HideOthers, None),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-m", Minimize, None),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-ctrl-f", Fullscreen, None),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("f11", Fullscreen, None),
    ]);
    use gpui::Menu as AppMenu;
    cx.set_menus([
        AppMenu::new("Koala").items([
            MenuItem::action("About Koala", AboutDesktop),
            MenuItem::separator(),
            MenuItem::submenu(AppMenu::new("Settings").items([
                MenuItem::action("Settings…", SettingsWindow),
                MenuItem::action("Reflection", OpenReflection),
            ])),
            MenuItem::separator(),
            MenuItem::action("Hide Koala", HideDesktop),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowOthers),
            MenuItem::separator(),
            MenuItem::action("Quit Koala", QuitApp),
        ]),
        AppMenu::new("File").items([
            MenuItem::action("New chat", NewConversation),
            MenuItem::action("Save Run Summary As…", SaveRunSummary),
            MenuItem::separator(),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        AppMenu::new("Edit").items([
            MenuItem::os_action("Undo", UndoEdit, OsAction::Undo),
            MenuItem::os_action("Redo", RedoEdit, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", CutEdit, OsAction::Cut),
            MenuItem::os_action("Copy", CopyEdit, OsAction::Copy),
            MenuItem::os_action("Paste", PasteEdit, OsAction::Paste),
            MenuItem::os_action("Select All", SelectEverything, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action("Emoji & Symbols", Characters),
        ]),
        AppMenu::new("View").items([
            MenuItem::action("Reload", RefreshView),
            MenuItem::separator(),
            MenuItem::action("Actual Size", ActualSize),
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
            MenuItem::separator(),
            MenuItem::action("Toggle Full Screen", Fullscreen),
            MenuItem::separator(),
            MenuItem::action("Workspace", ShowWorkspace),
            MenuItem::action("Clear Terminal Output", ClearTerminalOutput),
            MenuItem::action("Chat history", ShowHistory),
        ]),
        AppMenu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", ZoomWindow),
            MenuItem::separator(),
            MenuItem::action("Bring All to Front", BringForward),
        ]),
    ]);
}

// The desktop has one GPUI window per process. Scale layout coordinates on
// the UI thread and convert pointer positions back to the same units.
thread_local! {static ZOOM:std::cell::Cell<i8>=const{std::cell::Cell::new(0)};}
fn factor() -> f32 {
    ZOOM.with(|step| 1. + f32::from(step.get()) / 10.)
}
pub fn px(value: f32) -> Pixels {
    gpui::px(value * factor())
}
pub fn logical(value: Pixels) -> f32 {
    f32::from(value) / factor()
}
pub fn zoom(change: i8, w: &mut Window) {
    let step = ZOOM.with(|s| {
        if change == 0 {
            0
        } else {
            (s.get() + change).clamp(-4, 10)
        }
    });
    ZOOM.with(|s| s.set(step));
    w.set_rem_size(px(16.));
    w.refresh();
}
fn edit_key<T: Action>(
    name: &'static str,
    shift: bool,
    cx: &mut Context<Desktop>,
) -> impl Fn(&T, &mut Window, &mut App) + 'static {
    cx.listener(move |app, _: &T, w, cx| {
        let keystroke = Keystroke {
            key: name.into(),
            modifiers: Modifiers {
                platform: true,
                shift,
                ..Default::default()
            },
            ..Default::default()
        };
        app.keys(
            &KeyDownEvent {
                keystroke,
                is_held: false,
                prefer_character_input: false,
            },
            w,
            cx,
        );
    })
}
pub fn attach(root: Stateful<Div>, summary: bool, cx: &mut Context<Desktop>) -> Stateful<Div> {
    root.on_action(cx.listener(|_, _: &AboutDesktop, w, cx| {
        drop(w.prompt(
            PromptLevel::Info,
            "Koala",
            Some(concat!("Version ", env!("CARGO_PKG_VERSION"))),
            &["OK"],
            cx,
        ));
    }))
    .when(summary, |d| {
        d.on_action(cx.listener(|app, _: &SaveRunSummary, _, cx| app.export_summary(cx)))
    })
    .on_action(cx.listener(|_, _: &HideDesktop, _, cx| cx.hide()))
    .on_action(cx.listener(|_, _: &HideOthers, _, cx| cx.hide_other_apps()))
    .on_action(cx.listener(|_, _: &ShowOthers, _, cx| cx.unhide_other_apps()))
    .on_action(cx.listener(|app, _: &CloseWindow, w, cx| {
        app.close_desktop(false, w, cx);
    }))
    .on_action(edit_key::<UndoEdit>("z", false, cx))
    .on_action(edit_key::<RedoEdit>("z", true, cx))
    .on_action(edit_key::<CopyEdit>("c", false, cx))
    .on_action(edit_key::<CutEdit>("x", false, cx))
    .on_action(edit_key::<PasteEdit>("v", false, cx))
    .on_action(edit_key::<SelectEverything>("a", false, cx))
    .on_action(cx.listener(|_, _: &Characters, w, _| w.show_character_palette()))
    .on_action(cx.listener(|app, _: &ClearTerminalOutput, _, cx| {
        if app.view == View::Files
            && app.modal.is_none()
            && app.panel.overlay.is_none()
            && !app.menu
            && app
                .terminal
                .as_ref()
                .is_some_and(|t| t.finished && !t.has_shell())
        {
            app.terminal = None;
            if app.editor.key == "terminal" {
                app.editor = Editor::default();
            }
            cx.notify();
        }
    }))
    .on_action(cx.listener(|app, _: &RefreshView, w, cx| {
        if app.modal.is_none() && app.panel.overlay.is_none() {
            match app.view {
                View::Page => app.dispatch(RefreshPage, cx),
                View::Workspace if app.platform.browsing => app.dispatch(Navigate(3), cx),
                View::Model => app.dispatch(RefreshModels, cx),
                View::Tools => app.dispatch(panels::op(panels::Operation::RefreshCatalog), cx),
                _ => {}
            }
        }
        w.refresh();
        cx.notify();
    }))
    .on_action(cx.listener(|_, _: &ActualSize, w, cx| {
        zoom(0, w);
        cx.notify();
    }))
    .on_action(cx.listener(|_, _: &ZoomIn, w, cx| {
        zoom(1, w);
        cx.notify();
    }))
    .on_action(cx.listener(|_, _: &ZoomOut, w, cx| {
        zoom(-1, w);
        cx.notify();
    }))
    .on_action(cx.listener(|_, _: &Fullscreen, w, _| w.toggle_fullscreen()))
    .on_action(cx.listener(|_, _: &Minimize, w, _| w.minimize_window()))
    .on_action(cx.listener(|_, _: &ZoomWindow, w, _| w.zoom_window()))
    .on_action(cx.listener(|_, _: &BringForward, _, cx| cx.activate(true)))
}
