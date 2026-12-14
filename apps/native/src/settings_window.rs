//! "Einstellungen…": a window of its own, built from the kit's settings page.
//! Every field reads and writes `AppSettings`, so the main window and the
//! menus follow at once.

use gpui_kit::component::setting::{SettingField, SettingGroup, SettingItem, SettingPage, Settings as SettingsView};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;

use crate::settings::{AppSettings, Appearance, NyuMode, Settings};

pub struct SettingsWindow;

/// A dropdown over an enum's `ALL` list; the German label doubles as the value.
fn choice<T: Copy + PartialEq + 'static>(
    all: [(T, &'static str); 3],
    get: fn(&Settings) -> T,
    set: fn(&mut Settings, T),
) -> SettingField<SharedString> {
    SettingField::dropdown(
        all.iter().map(|(_, label)| (SharedString::from(*label), SharedString::from(*label))).collect(),
        move |cx| {
            let current = get(AppSettings::get(cx));
            all.iter().find(|(value, _)| *value == current).map_or("", |(_, label)| label).into()
        },
        move |label, cx| {
            if let Some((value, _)) = all.iter().find(|(_, l)| *l == label.as_ref()) {
                AppSettings::update(cx, |s| set(s, *value));
            }
        },
    )
}

fn switch(get: fn(&Settings) -> bool, set: fn(&mut Settings, bool)) -> SettingField<bool> {
    SettingField::switch(move |cx| get(AppSettings::get(cx)), move |on, cx| AppSettings::update(cx, |s| set(s, on)))
}

/// One switch per plugin, with its sentence; the "Plugins" menu follows at once.
fn plugins_page() -> SettingPage {
    let items = crate::plugins::PLUGINS.iter().map(|plugin| {
        let id = plugin.id;
        SettingItem::new(
            plugin.name,
            SettingField::switch(
                move |cx| AppSettings::get(cx).plugins.enabled(id),
                move |on, cx| AppSettings::update(cx, |s| s.plugins.set_enabled(id, on)),
            ),
        )
        .description(plugin.description)
    });
    let mut group = SettingGroup::new().title("Plugins");
    for item in items {
        group = group.item(item);
    }
    SettingPage::new("Plugins").group(group)
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div().size_full().bg(theme.background).text_color(theme.foreground).child(
            SettingsView::new("uwunotes-settings").page(
                SettingPage::new("Allgemein")
                    .group(
                        SettingGroup::new()
                            .title("Darstellung")
                            .item(SettingItem::new("Design", choice(Appearance::ALL, |s| s.appearance, |s, v| s.appearance = v)))
                            .item(SettingItem::new("Zeilennummern", switch(|s| s.line_numbers, |s, v| s.line_numbers = v)))
                            .item(SettingItem::new("Zeilenumbruch", switch(|s| s.soft_wrap, |s, v| s.soft_wrap = v))),
                    )
                    .group(
                        SettingGroup::new().title("Tabs").item(
                            SettingItem::new("Vor dem Schließen fragen", switch(|s| s.confirm_close, |s, v| s.confirm_close = v))
                                .description("Aus: Ungespeicherter Text eines geschlossenen Tabs kommt ohne Nachfrage in den Papierkorb."),
                        ),
                    )
                    .group(
                        SettingGroup::new().title("Nyu").item(
                            SettingItem::new("Nyu", choice(NyuMode::ALL, |s| s.nyu, |s, v| s.nyu = v))
                                .description("Ruhig: nur beim Speichern, bei leerem Fenster und bei langer Suche. Nie im Weg."),
                        ),
                    ),
            )
            .page(plugins_page()),
        )
    }
}

pub fn open(cx: &mut App) -> Task<Result<(AnyWindowHandle, Entity<SettingsWindow>)>> {
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(640.), px(480.)), cx)),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, |window, cx| {
        window.set_window_title("Einstellungen – UwUNotes");
        cx.new(|_| SettingsWindow)
    })
}
