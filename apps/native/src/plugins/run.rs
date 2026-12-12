//! Befehl ausführen (NppExec's job): a command line, run by the system shell
//! in the folder of the tab's file, with its output in a panel under the
//! editor. Off by default: a plugin that runs what is typed into it is not for
//! someone who does not know it is there.
//!
//! `{datei}`, `{ordner}`, `{name}`, `{ext}` and `{auswahl}` are filled in and
//! quoted for the shell by `uwunotes-run`, so a file name never becomes shell
//! syntax. "Stopp" ends the command and everything it started.

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme as _, IconName, Sizable as _};
use gpui_kit::*;
use uwunotes_run::{Killer, Placeholders, Shell, Stream};

use super::*;
use crate::notes::Notes;
use crate::settings::AppSettings;

enum Event {
    Started(Arc<Killer>),
    Output(String, bool),
    Finished(Result<uwunotes_run::Finished, String>),
}

pub struct RunPanel {
    notes: WeakEntity<Notes>,
    command: Entity<InputState>,
    output: Entity<EditorState>,
    text: String,
    killer: Option<Arc<Killer>>,
    status: SharedString,
    _subscription: Subscription,
}

impl RunPanel {
    fn new(notes: WeakEntity<Notes>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let last = AppSettings::get(cx).plugins.run_command.clone();
        let command = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Befehl, z. B. python {datei}  ·  {datei} {ordner} {name} {ext} {auswahl}").default_value(last)
        });
        let output = cx.new(|cx| EditorState::new(window, cx).line_number(false).soft_wrap(true));
        let subscription = cx.subscribe_in(&command, window, |this, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { .. } = event {
                this.start(window, cx);
            }
        });
        command.update(cx, |state, cx| state.focus(window, cx));
        Self { notes, command, output, text: String::new(), killer: None, status: "Enter führt den Befehl aus.".into(), _subscription: subscription }
    }

    fn shell(cx: &App) -> Shell {
        match AppSettings::get(cx).plugins.run_shell {
            RunShell::Cmd => Shell::Cmd,
            RunShell::PowerShell => Shell::PowerShell,
        }
        .effective()
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.killer.is_some() {
            return;
        }
        let template = self.command.read(cx).value().to_string();
        if template.trim().is_empty() {
            return;
        }
        AppSettings::update(cx, |s| s.plugins.run_command = template.clone());
        let Some(notes) = self.notes.upgrade() else { return };
        let (file, selection) = {
            let notes = notes.read(cx);
            let file = notes.active_file().map(|f| f.path.clone());
            let selection = notes.active_editor(cx).map(|e| e.read(cx).selected_value().to_string()).unwrap_or_default();
            (file, selection)
        };
        let shell = Self::shell(cx);
        let line = match uwunotes_run::expand(&template, shell, &Placeholders { file: file.as_deref(), selection: &selection }) {
            Ok(line) => line,
            Err(uwunotes_run::QuoteError::NoFile(name)) => {
                self.status = format!("{{{name}}} braucht eine gespeicherte Datei.").into();
                cx.notify();
                return;
            }
            Err(uwunotes_run::QuoteError::LineBreakForCmd(name)) => {
                self.status = format!("{{{name}}} enthält einen Zeilenumbruch, den cmd nicht übernehmen kann.").into();
                cx.notify();
                return;
            }
            Err(uwunotes_run::QuoteError::Nul(name)) => {
                self.status = format!("{{{name}}} enthält ein NUL-Zeichen.").into();
                cx.notify();
                return;
            }
        };
        let cwd: PathBuf = file
            .as_deref()
            .and_then(|f| f.parent().map(PathBuf::from))
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        self.text = format!("> {template}\n");
        self.status = format!("Läuft in {} …", cwd.display()).into();
        self.show_output(window, cx);

        let (sender, receiver) = async_channel::unbounded::<Event>();
        std::thread::spawn(move || {
            let started = sender.clone();
            let output = sender.clone();
            let finished = uwunotes_run::run(
                shell,
                &line,
                &cwd,
                move |killer| {
                    started.send_blocking(Event::Started(killer)).ok();
                },
                move |chunks, dropped| {
                    let text: String = chunks
                        .into_iter()
                        .map(|chunk| match chunk.stream {
                            Stream::Stdout => chunk.text,
                            Stream::Stderr => chunk.text,
                        })
                        .collect();
                    output.send_blocking(Event::Output(text, dropped)).ok();
                },
            );
            sender.send_blocking(Event::Finished(finished.map_err(|e| e.to_string()))).ok();
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = receiver.recv().await {
                let alive = this.update_in(cx, |this, window, cx| this.on_event(event, window, cx));
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::Started(killer) => self.killer = Some(killer),
            Event::Output(text, dropped) => {
                if dropped {
                    // Older output was dropped to stay under the cap: keep the tail here too.
                    let cut = self.text.len().saturating_sub(uwunotes_run::OUTPUT_LIMIT);
                    let cut = (cut..self.text.len()).find(|&i| self.text.is_char_boundary(i)).unwrap_or(0);
                    self.text.drain(..cut);
                }
                self.text.push_str(&text);
                self.show_output(window, cx);
            }
            Event::Finished(result) => {
                let killed = self.killer.take().is_some_and(|k| k.was_killed());
                self.status = match result {
                    Ok(_) if killed => "Abgebrochen.".into(),
                    Ok(finished) => match finished.code {
                        Some(0) => format!("Fertig nach {} ms.", finished.millis).into(),
                        Some(code) => format!("Beendet mit Code {code} nach {} ms.", finished.millis).into(),
                        None => "Beendet.".into(),
                    },
                    Err(error) => format!("Konnte nicht gestartet werden: {error}").into(),
                };
            }
        }
        cx.notify();
    }

    fn show_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text.clone();
        self.output.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            let end = state.value().len();
            state.set_selected_range(end..end, cx);
        });
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(killer) = &self.killer {
            killer.kill();
        }
        cx.notify();
    }
}

impl Render for RunPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        let running = self.killer.is_some();
        let shell_choice = cfg!(windows).then(|| {
            let current = AppSettings::get(cx).plugins.run_shell;
            let label = match current {
                RunShell::Cmd => "cmd",
                RunShell::PowerShell => "PowerShell",
            };
            Button::new("run-shell").ghost().xsmall().label(label).tooltip("Shell wechseln").on_click(cx.listener(move |_, _, _, cx| {
                let next = if current == RunShell::Cmd { RunShell::PowerShell } else { RunShell::Cmd };
                AppSettings::update(cx, |s| s.plugins.run_shell = next);
                cx.notify();
            }))
        });
        v_flex()
            .h(px(220.))
            .border_t_1()
            .border_color(border)
            .child(
                h_flex()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .children(shell_choice)
                    .child(div().flex_1().child(Input::new(&self.command)))
                    .child(if running {
                        Button::new("run-stop").small().label("Stopp").on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
                    } else {
                        Button::new("run-start").primary().small().label("Ausführen").on_click(cx.listener(|this, _, window, cx| this.start(window, cx)))
                    })
                    .child(Button::new("run-close").ghost().xsmall().icon(IconName::Close).tooltip("Schließen").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.stop(cx);
                            if let Some(notes) = this.notes.upgrade() {
                                notes.update(cx, |notes, cx| {
                                    notes.plugins.run = None;
                                    cx.notify();
                                });
                            }
                        },
                    ))),
            )
            .child(div().flex_1().min_h_0().child(Editor::new(&self.output).h_full().bordered(false).readonly(true)))
            .child(div().px_2().text_xs().text_color(muted).child(self.status.clone()))
    }
}

pub fn open(notes: &mut Notes, _: &OpenRunCommand, window: &mut Window, cx: &mut Context<Notes>) {
    if let Some(panel) = &notes.plugins.run {
        let input = panel.read(cx).command.clone();
        input.update(cx, |state, cx| state.focus(window, cx));
        return;
    }
    let weak = cx.entity().downgrade();
    notes.plugins.run = Some(cx.new(|cx| RunPanel::new(weak, window, cx)));
    cx.notify();
}
