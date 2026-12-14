//! Hex-Ansicht: the bytes of the tab's file as offset, hex and ASCII, in a
//! window of its own. Read only, like the Tauri app's: it shows what is on
//! disk (not unsaved changes) and never writes. A tab without a file shows
//! its text as UTF-8.
//!
//! Only the rows on screen are read, a 64 KiB page at a time, so a file of
//! several gigabytes opens as fast as a small one.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::PathBuf;

use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _};
use gpui_kit::*;

use super::text::hex_row;
use super::*;
use crate::notes::Notes;

const PAGE: u64 = 64 * 1024;
const ROW: u64 = 16;
/// Pages kept in memory; scrolling back and forth stays fast, memory flat.
const CACHE_PAGES: usize = 64;

enum Source {
    File { file: RefCell<File>, pages: RefCell<HashMap<u64, Vec<u8>>> },
    Bytes(Vec<u8>),
}

pub struct HexView {
    source: Source,
    len: u64,
    title: SharedString,
    error: Option<SharedString>,
}

impl HexView {
    fn bytes(&self, offset: u64) -> Vec<u8> {
        let end = (offset + ROW).min(self.len);
        match &self.source {
            Source::Bytes(bytes) => bytes[offset as usize..end as usize].to_vec(),
            Source::File { file, pages } => {
                let page_start = offset / PAGE * PAGE;
                let mut pages = pages.borrow_mut();
                if !pages.contains_key(&page_start) {
                    if pages.len() >= CACHE_PAGES {
                        pages.clear();
                    }
                    let mut buffer = vec![0; PAGE.min(self.len - page_start) as usize];
                    let mut file = file.borrow_mut();
                    let read = file.seek(SeekFrom::Start(page_start)).and_then(|_| file.read_exact(&mut buffer));
                    if read.is_err() {
                        buffer.clear();
                    }
                    pages.insert(page_start, buffer);
                }
                let page = &pages[&page_start];
                let from = (offset - page_start) as usize;
                let to = ((end - page_start) as usize).min(page.len());
                page.get(from..to).map_or_else(Vec::new, <[u8]>::to_vec)
            }
        }
    }
}

impl Render for HexView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, foreground, muted, border) = (theme.background, theme.foreground, theme.muted_foreground, theme.border);
        let mono = theme.mono_font_family.clone();
        let rows = self.len.div_ceil(ROW) as usize;
        let header = h_flex()
            .px_3()
            .py_1()
            .gap_2()
            .text_xs()
            .text_color(muted)
            .border_b_1()
            .border_color(border)
            .child(self.title.clone())
            .child(format!("· {} Bytes · nur ansehen", self.len));
        let body: AnyElement = match &self.error {
            Some(error) => div().p_3().child(error.clone()).into_any_element(),
            None => uniform_list(
                "hex-rows",
                rows,
                cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                    let muted = cx.theme().muted_foreground;
                    range
                        .map(|row| {
                            let offset = row as u64 * ROW;
                            let (address, hex, ascii) = hex_row(offset, &this.bytes(offset));
                            h_flex()
                                .px_3()
                                .gap_4()
                                .child(div().text_color(muted).child(address))
                                .child(div().w(px(400.)).child(hex))
                                .child(div().child(ascii))
                        })
                        .collect()
                }),
            )
            .size_full()
            .into_any_element(),
        };
        v_flex()
            .size_full()
            .bg(background)
            .text_color(foreground)
            .font_family(mono)
            .text_sm()
            .child(header)
            .child(div().flex_1().min_h_0().child(body))
    }
}

pub fn open(notes: &mut Notes, _: &OpenHexView, _: &mut Window, cx: &mut Context<Notes>) {
    let path: Option<PathBuf> = notes.active_file().map(|f| f.path.clone());
    let name = notes.active_doc_id().and_then(|id| notes.doc_name(&id)).unwrap_or_default();
    let text = match &path {
        Some(_) => None,
        None => notes.active_editor(cx).map(|e| e.read(cx).value().to_string()),
    };
    let view = move |cx: &mut App| -> HexView {
        match path {
            Some(path) => match File::open(&path).and_then(|f| Ok((f.metadata()?.len(), f))) {
                Ok((len, file)) => HexView {
                    source: Source::File { file: RefCell::new(file), pages: RefCell::default() },
                    len,
                    title: path.display().to_string().into(),
                    error: None,
                },
                Err(error) => HexView {
                    source: Source::Bytes(Vec::new()),
                    len: 0,
                    title: path.display().to_string().into(),
                    error: Some(format!("Die Datei ließ sich nicht lesen: {error}").into()),
                },
            },
            None => {
                let bytes = text.unwrap_or_default().into_bytes();
                let _ = cx;
                HexView { len: bytes.len() as u64, source: Source::Bytes(bytes), title: format!("{name} (ungespeichert, UTF-8)").into(), error: None }
            }
        }
    };
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(760.), px(560.)), cx)),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, move |window, cx| {
        let view = view(cx);
        window.set_window_title(&format!("Hex-Ansicht – {}", view.title));
        cx.new(|_| view)
    })
    .detach_and_log_err(cx);
}
