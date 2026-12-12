//! The GPUI side (feature `gpui`): the editor pane the app puts in a tab, its
//! actions and keys, the Cisco grammar registration and the large-file view.
//!
//! The app calls [`init`] once after `gpui_kit::init`, shows an [`EditorPane`]
//! for a normal file and a [`LargeView`] for one at or above the size limit
//! ([`crate::large::is_large`]).

use std::ops::Range;
use std::time::Duration;

use gpui_kit::component::highlighter::{LanguageConfig, LanguageRegistry};
use gpui_kit::component::input::{Editor, EditorState};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _};
use gpui_kit::*;
use uwunotes_fs::large::{LargeFile, LargeInfo};

use crate::column::{Block, Step};
use crate::large::LineCache;
use crate::{cisco, select};

actions!(
    uwunotes_editor,
    [
        SelectNextOccurrence,
        SelectAllOccurrences,
        ColumnSelectUp,
        ColumnSelectDown,
        ColumnSelectLeft,
        ColumnSelectRight,
        FoldAll,
        UnfoldAll,
        FoldLevel1,
        FoldLevel2,
        FoldLevel3,
        FoldLevel4,
        FoldLevel5,
        FoldLevel6,
        FoldLevel7,
        FoldLevel8,
    ]
);

/// The key context of gpui-component's editor. Binding there, after its own
/// keys, makes ours win where they overlap (it puts extra cursors on
/// Alt+Shift+Up/Down; Notepad++ users expect a block there).
const INPUT_CONTEXT: &str = "Input";

/// Registers the Cisco grammar and the editor's keys. Once, at start.
pub fn init(cx: &mut App) {
    LanguageRegistry::singleton().register(
        cisco::NAME,
        &LanguageConfig::new(
            cisco::NAME,
            cisco::language(),
            vec![],
            cisco::HIGHLIGHTS,
            "",
            "",
        ),
    );
    cx.bind_keys(key_bindings());
}

/// The keys, next to each other so the menus can show them. The Tauri version
/// used CodeMirror's keys for selecting matches and folding (Ctrl+D,
/// Ctrl+Shift+L, Ctrl+Alt+[ / ]), Notepad++'s for blocks and fold levels
/// (Alt+Shift+arrows, Alt+1…8); muscle memory carries over.
///
/// Keys are spelled out per platform: `secondary-` panics in this GPUI.
pub fn key_bindings() -> Vec<KeyBinding> {
    #[cfg(target_os = "macos")]
    const K: [&str; 16] = [
        "cmd-d",
        "cmd-shift-l",
        "cmd-alt-shift-up",
        "cmd-alt-shift-down",
        "cmd-alt-shift-left",
        "cmd-alt-shift-right",
        "cmd-alt-[",
        "cmd-alt-]",
        "cmd-alt-1",
        "cmd-alt-2",
        "cmd-alt-3",
        "cmd-alt-4",
        "cmd-alt-5",
        "cmd-alt-6",
        "cmd-alt-7",
        "cmd-alt-8",
    ];
    #[cfg(not(target_os = "macos"))]
    const K: [&str; 16] = [
        "ctrl-d",
        "ctrl-shift-l",
        "alt-shift-up",
        "alt-shift-down",
        "alt-shift-left",
        "alt-shift-right",
        "ctrl-alt-[",
        "ctrl-alt-]",
        "alt-1",
        "alt-2",
        "alt-3",
        "alt-4",
        "alt-5",
        "alt-6",
        "alt-7",
        "alt-8",
    ];
    let c = Some(INPUT_CONTEXT);
    vec![
        KeyBinding::new(K[0], SelectNextOccurrence, c),
        KeyBinding::new(K[1], SelectAllOccurrences, c),
        KeyBinding::new(K[2], ColumnSelectUp, c),
        KeyBinding::new(K[3], ColumnSelectDown, c),
        KeyBinding::new(K[4], ColumnSelectLeft, c),
        KeyBinding::new(K[5], ColumnSelectRight, c),
        KeyBinding::new(K[6], FoldAll, c),
        KeyBinding::new(K[7], UnfoldAll, c),
        KeyBinding::new(K[8], FoldLevel1, c),
        KeyBinding::new(K[9], FoldLevel2, c),
        KeyBinding::new(K[10], FoldLevel3, c),
        KeyBinding::new(K[11], FoldLevel4, c),
        KeyBinding::new(K[12], FoldLevel5, c),
        KeyBinding::new(K[13], FoldLevel6, c),
        KeyBinding::new(K[14], FoldLevel7, c),
        KeyBinding::new(K[15], FoldLevel8, c),
    ]
}

/// [`select::select_next`] or [`select::select_all`].
type SelectionFn = fn(&str, &[Range<usize>]) -> Vec<Range<usize>>;

/// One open text document: gpui-component's code editor with line numbers,
/// folding and colouring, plus the actions above.
pub struct EditorPane {
    pub state: Entity<EditorState>,
    /// The keyboard block being built, and the selections it last set: when
    /// the user has since clicked or typed elsewhere, the next block starts
    /// fresh at the cursor.
    block: Option<(Block, Vec<Range<usize>>)>,
}

impl EditorPane {
    /// `language` from [`crate::language_for`].
    pub fn new(
        text: String,
        language: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .folding(true)
                .language(language)
                .default_value(text)
        });
        Self::from_state(state)
    }

    /// For an editor the app has configured itself (wrap, line numbers from
    /// its settings) and subscribes to.
    pub fn from_state(state: Entity<EditorState>) -> Self {
        Self { state, block: None }
    }

    fn select_next(&mut self, _: &SelectNextOccurrence, _: &mut Window, cx: &mut Context<Self>) {
        self.with_selections(cx, select::select_next);
    }

    fn select_all(&mut self, _: &SelectAllOccurrences, _: &mut Window, cx: &mut Context<Self>) {
        self.with_selections(cx, select::select_all);
    }

    /// The editor lists the active selection first; `select` keeps the
    /// newest last. The newest becomes the active one, so the view follows it.
    fn with_selections(&mut self, cx: &mut Context<Self>, f: SelectionFn) {
        self.block = None;
        self.state.update(cx, |state, cx| {
            let text = state.value();
            let mut selections: Vec<Range<usize>> = state
                .selections()
                .into_iter()
                .map(|(range, _)| range)
                .collect();
            if selections.is_empty() {
                return;
            }
            selections.rotate_left(1);
            let mut next = f(&text, &selections);
            if next.is_empty() {
                return;
            }
            next.rotate_right(1);
            state.set_selections(next.into_iter().map(|range| (range, false)).collect(), cx);
        });
    }

    fn column(&mut self, step: Step, cx: &mut Context<Self>) {
        let previous = self.block.take();
        let block = self.state.update(cx, |state, cx| {
            let text = state.value();
            let current = sorted(state.selections());
            let block = match previous {
                Some((block, set)) if set == current => block,
                _ => Block::at(&text, state.cursor()),
            }
            .step(&text, step);
            let mut ranges = block.ranges(&text);
            // The head's line is the active selection: that is where the view scrolls.
            let head = block.head.line - block.head.line.min(block.anchor.line);
            if head < ranges.len() {
                let active = ranges.remove(head);
                ranges.insert(0, active);
            }
            state.set_selections(ranges.into_iter().map(|range| (range, false)).collect(), cx);
            (block, sorted(state.selections()))
        });
        self.block = Some(block);
    }

    fn fold_level(&mut self, level: usize, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, cx| state.fold_at_level(level, cx));
    }
}

fn sorted(selections: Vec<(Range<usize>, bool)>) -> Vec<Range<usize>> {
    let mut ranges: Vec<_> = selections.into_iter().map(|(range, _)| range).collect();
    ranges.sort_by_key(|range| (range.start, range.end));
    ranges
}

impl Focusable for EditorPane {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        Focusable::focus_handle(self.state.read(cx), cx)
    }
}

impl Render for EditorPane {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(|this, _: &ColumnSelectUp, _, cx| this.column(Step::Up, cx)))
            .on_action(cx.listener(|this, _: &ColumnSelectDown, _, cx| this.column(Step::Down, cx)))
            .on_action(cx.listener(|this, _: &ColumnSelectLeft, _, cx| this.column(Step::Left, cx)))
            .on_action(
                cx.listener(|this, _: &ColumnSelectRight, _, cx| this.column(Step::Right, cx)),
            )
            .on_action(cx.listener(|this, _: &FoldAll, _, cx| {
                this.state.update(cx, |state, cx| state.fold_all(cx))
            }))
            .on_action(cx.listener(|this, _: &UnfoldAll, _, cx| {
                this.state.update(cx, |state, cx| state.unfold_all(cx))
            }))
            .on_action(cx.listener(|this, _: &FoldLevel1, _, cx| this.fold_level(1, cx)))
            .on_action(cx.listener(|this, _: &FoldLevel2, _, cx| this.fold_level(2, cx)))
            .on_action(cx.listener(|this, _: &FoldLevel3, _, cx| this.fold_level(3, cx)))
            .on_action(cx.listener(|this, _: &FoldLevel4, _, cx| this.fold_level(4, cx)))
            .on_action(cx.listener(|this, _: &FoldLevel5, _, cx| this.fold_level(5, cx)))
            .on_action(cx.listener(|this, _: &FoldLevel6, _, cx| this.fold_level(6, cx)))
            .on_action(cx.listener(|this, _: &FoldLevel7, _, cx| this.fold_level(7, cx)))
            .on_action(cx.listener(|this, _: &FoldLevel8, _, cx| this.fold_level(8, cx)))
            .child(Editor::new(&self.state).h_full().bordered(false))
    }
}

/// How often a fully counted file is checked for growth (a followed log).
const FOLLOW: Duration = Duration::from_secs(1);

/// A file too large for the editor, shown read-only a screen at a time while
/// `uwunotes_fs::large` counts its lines in the background and follows it if
/// it grows.
pub struct LargeView {
    file: LargeFile,
    info: LargeInfo,
    cache: LineCache,
    scroll: UniformListScrollHandle,
    error: Option<SharedString>,
    focus: FocusHandle,
    _indexer: Task<()>,
}

impl LargeView {
    /// `file` from `LargeFile::open`, which is where a missing or unreadable
    /// file shows up, before there is a view.
    pub fn new(file: LargeFile, cx: &mut Context<Self>) -> Self {
        Self {
            info: file.info(),
            file,
            cache: LineCache::default(),
            scroll: UniformListScrollHandle::new(),
            error: None,
            focus: cx.focus_handle(),
            _indexer: Self::index(cx),
        }
    }

    pub fn info(&self) -> &LargeInfo {
        &self.info
    }

    /// Counts a step at a time off the main thread; once complete, looks for
    /// growth every [`FOLLOW`]. Ends with the view.
    fn index(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| loop {
            let Ok(file) = this.update(cx, |this, _| this.file.clone()) else {
                return;
            };
            let (file, counted) = cx
                .background_executor()
                .spawn(async move {
                    let mut file = file;
                    let counted = file.index_more();
                    (file, counted)
                })
                .await;
            let complete = this.update(cx, |this, cx| {
                let complete = match counted {
                    Ok(info) => {
                        this.file = file;
                        let complete = info.complete;
                        this.info = info;
                        complete
                    }
                    Err(error) => {
                        this.error = Some(error.to_string().into());
                        true
                    }
                };
                cx.notify();
                complete
            });
            match complete {
                Ok(true) => cx.background_executor().timer(FOLLOW).await,
                Ok(false) => {}
                Err(_) => return,
            }
        })
    }

    fn rows(&mut self, range: Range<usize>, cx: &mut Context<Self>) -> Vec<Div> {
        let theme = cx.theme();
        let (muted, font) = (theme.muted_foreground, theme.mono_font_family.clone());
        let first = range.start;
        let rows = match self
            .cache
            .rows(&self.file, range.start as u64..range.end as u64)
        {
            Ok(rows) => rows.to_vec(),
            Err(error) => {
                self.error = Some(error.to_string().into());
                Vec::new()
            }
        };
        rows.into_iter()
            .enumerate()
            .map(|(i, line)| {
                let text = if line.cut {
                    format!("{} …", line.text)
                } else {
                    line.text
                };
                h_flex()
                    .font_family(font.clone())
                    .whitespace_nowrap()
                    .child(
                        div()
                            .w(px(72.))
                            .pr_2()
                            .flex_none()
                            .text_color(muted)
                            .child((first + i + 1).to_string()),
                    )
                    .child(text)
            })
            .collect()
    }
}

impl Focusable for LargeView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for LargeView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lines = self.file.lines() as usize;
        let muted = cx.theme().muted_foreground;
        let status: SharedString = match &self.error {
            Some(error) => error.clone(),
            None if self.info.complete => {
                format!("Große Datei · {lines} Zeilen · nur lesen").into()
            }
            None => format!("Große Datei · {lines} Zeilen bisher, zählt noch … · nur lesen").into(),
        };
        v_flex()
            .size_full()
            .track_focus(&self.focus)
            .child(
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(muted)
                    .child(status),
            )
            .child(
                uniform_list(
                    "large-lines",
                    lines,
                    cx.processor(|this, range: Range<usize>, _, cx| this.rows(range, cx)),
                )
                .track_scroll(&self.scroll)
                .flex_1()
                .px_2(),
            )
    }
}
