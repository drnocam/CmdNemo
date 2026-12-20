//! Man sayfasından (ya da yapıştırılan `--help` metninden) tanım üretme ve güncelleme.

use std::{
    cell::Cell,
    collections::BTreeSet,
    ops::Range,
    process::{Command, Stdio},
    rc::Rc,
};

use cmd_builder_core::{CommandSpec, ManPage, Text};
use gpui_kit::{
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        dialog::DialogFooter,
        h_flex,
        input::{Input, InputEvent, InputState, Textarea, TextareaState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    i18n::{self, tr},
    library::Library,
    ui::label,
};

const ROW: f32 = 28.;
/// Sayfada artık geçmeyenlerden en çok bu kadarı yazılır.
const GONE_LIMIT: usize = 12;

/// Onaylanan tanım; henüz kaydedilmemiştir.
type OnApply = Rc<dyn Fn(CommandSpec, &mut Window, &mut App)>;

struct ManImport {
    library: Entity<Library>,
    /// Güncellenen tanım; yeni tanımda `None`.
    base: Option<CommandSpec>,
    program: Entity<InputState>,
    paste: Entity<TextareaState>,
    filter: Entity<InputState>,
    page: Option<ManPage>,
    /// Sayfada olup tanımda olmayan seçenekler.
    fresh: Vec<usize>,
    picked: BTreeSet<usize>,
    message: Option<SharedString>,
    fetching: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    _subs: [Subscription; 2],
}

/// `base` verilirse o tanım güncellenir, yoksa yenisi üretilir.
pub fn open(
    library: Entity<Library>,
    base: Option<CommandSpec>,
    on_apply: impl Fn(CommandSpec, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let on_apply: OnApply = Rc::new(on_apply);
    let title = match &base {
        Some(spec) => tr!(
            "spec.man_update_title",
            name = spec.name.get(i18n::current(cx))
        ),
        None => tr!("spec.man_title"),
    };
    let update = base.is_some();
    let view = cx.new(|cx| ManImport::new(library, base, window, cx));
    if update {
        view.update(cx, |view, cx| view.fetch(cx));
    }
    let first = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            let field = view.read(cx).program.focus_handle(cx);
            field.focus(window, cx);
        }
        let max_h = window.viewport_size().height - px(260.);
        let state = view.read(cx);
        let count = state.picked.len();
        let ready = state.page.is_some() && count > 0;
        let text = if update {
            tr!("spec.man_apply", count = count)
        } else {
            tr!("spec.man_apply_new", count = count)
        };
        let (target, on_apply) = (view.clone(), on_apply.clone());
        dialog
            .title(title.clone())
            .w(px(680.))
            .overlay_closable(false)
            // Enter alanlarda "Getir" demektir; pencereyi kapatmasın.
            .on_ok(|_, _, _| false)
            .child(
                div()
                    .id("man-body")
                    .max_h(max_h)
                    .overflow_y_scroll()
                    .child(view.clone()),
            )
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("man-cancel")
                            .outline()
                            .label(tr!("common.cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("man-apply")
                            .primary()
                            .label(text)
                            .disabled(!ready)
                            .on_click(move |_, window, cx| {
                                let Some(spec) = target.read(cx).result(cx) else {
                                    return;
                                };
                                window.close_dialog(cx);
                                on_apply(spec, window, cx);
                            }),
                    ),
            )
    });
}

impl ManImport {
    fn new(
        library: Entity<Library>,
        base: Option<CommandSpec>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = base.as_ref().map(|spec| spec.program.clone());
        let program = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr!("spec.f_program_hint"))
                .default_value(name.unwrap_or_default())
        });
        let paste = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder(tr!("spec.man_paste_hint"))
        });
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("spec.man_filter")));
        let _subs = [
            cx.subscribe(&program, |this: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.fetch(cx);
                }
            }),
            cx.subscribe(&filter, |_: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }),
        ];
        Self {
            library,
            base,
            program,
            paste,
            filter,
            page: None,
            fresh: Vec::new(),
            picked: BTreeSet::new(),
            message: None,
            fetching: None,
            scroll: UniformListScrollHandle::new(),
            _subs,
        }
    }

    fn program(&self, cx: &App) -> String {
        let text = self.program.read(cx).value();
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn fetch(&mut self, cx: &mut Context<Self>) {
        let program = self.program(cx);
        let Some(page) = page_name(&program) else {
            self.message = Some(tr!("spec.man_bad_name"));
            cx.notify();
            return;
        };
        self.message = None;
        let text = cx.background_spawn(async move { man_text(&page) });
        // Yeni istek eskisini düşürür.
        self.fetching = Some(cx.spawn(async move |this, cx| {
            let text = text.await;
            let _ = this.update(cx, |this, cx| {
                this.fetching = None;
                match text {
                    Some(text) => this.parse(&text, cx),
                    None => {
                        this.clear();
                        this.message = Some(tr!("spec.man_missing", name = program));
                        cx.notify();
                    }
                }
            });
        }));
        cx.notify();
    }

    fn clear(&mut self) {
        self.page = None;
        self.fresh.clear();
        self.picked.clear();
    }

    fn parse(&mut self, text: &str, cx: &mut Context<Self>) {
        self.clear();
        let page = ManPage::parse(text);
        if page.options.is_empty() {
            self.message = Some(tr!("spec.man_no_options"));
        } else {
            self.message = None;
            self.fresh = match &self.base {
                Some(spec) => spec.man_new(&page),
                None => (0..page.options.len()).collect(),
            };
            self.picked = self.fresh.iter().copied().collect();
            self.page = Some(page);
        }
        cx.notify();
    }

    fn parse_pasted(&mut self, cx: &mut Context<Self>) {
        // Yapıştırılan metin komutun adını vermez.
        if page_name(&self.program(cx)).is_none() {
            self.message = Some(tr!("spec.man_bad_name"));
            cx.notify();
            return;
        }
        self.fetching = None;
        let text = self.paste.read(cx).value().to_string();
        self.parse(&text, cx);
    }

    fn result(&self, cx: &App) -> Option<CommandSpec> {
        let page = self.page.as_ref()?;
        let mut spec = match &self.base {
            Some(spec) => spec.clone(),
            None => {
                let program = self.program(cx);
                let id = CommandSpec::id_for(&program);
                CommandSpec {
                    id: self.library.read(cx).fresh_spec_id(&id),
                    name: Text::Same(program.clone()),
                    tags: vec![program.clone()],
                    program,
                    ..CommandSpec::default()
                }
            }
        };
        spec.merge_man(page, &self.picked);
        Some(spec)
    }

    /// Süzgece uyan yeni seçenekler.
    fn shown(&self, cx: &App) -> Vec<usize> {
        let Some(page) = &self.page else {
            return Vec::new();
        };
        let query = self.filter.read(cx).value().trim().to_lowercase();
        self.fresh
            .iter()
            .copied()
            .filter(|ix| {
                let option = &page.options[*ix];
                query.is_empty()
                    || option.flags().to_lowercase().contains(&query)
                    || option.help.to_lowercase().contains(&query)
            })
            .collect()
    }

    fn row(&self, ix: usize, cx: &mut Context<Self>) -> Option<AnyElement> {
        let option = self.page.as_ref()?.options.get(ix)?;
        let theme = cx.theme();
        let (muted, mono) = (theme.muted_foreground, theme.mono_font_family.clone());
        Some(
            h_flex()
                .h(px(ROW))
                .w_full()
                .gap_2()
                .child(
                    Checkbox::new(("man-option", ix))
                        .checked(self.picked.contains(&ix))
                        .label(option.flags())
                        .font_family(mono)
                        .flex_none()
                        .on_click(cx.listener(move |this, on: &bool, _, cx| {
                            if *on {
                                this.picked.insert(ix);
                            } else {
                                this.picked.remove(&ix);
                            }
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(muted)
                        .child(option.help.clone()),
                )
                .into_any_element(),
        )
    }

    fn results(&self, page: &ManPage, cx: &mut Context<Self>) -> Div {
        let muted = cx.theme().muted_foreground;
        let shown = self.shown(cx);
        let count = self.fresh.len();
        let title = match &self.base {
            None => tr!("spec.man_found", count = count),
            Some(_) if count == 0 => tr!("spec.man_up_to_date"),
            Some(_) => tr!("spec.man_found_new", count = count),
        };
        let gone = self.base.as_ref().map(|spec| spec.man_gone(page));
        let gone = gone.filter(|gone| !gone.is_empty()).map(|gone| {
            let more = if gone.len() > GONE_LIMIT { "…" } else { "" };
            let names = gone[..gone.len().min(GONE_LIMIT)].join(", ") + more;
            tr!("spec.man_gone", names = names)
        });
        let (all, none) = (shown.clone(), shown.clone());
        let height = px(ROW * shown.len().min(10) as f32);
        v_flex()
            .gap_2()
            .child(div().text_sm().child(title))
            .when(count > 0, |el| {
                el.child(
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&self.filter).small()))
                        .child(
                            Button::new("man-all")
                                .label(tr!("spec.man_all"))
                                .xsmall()
                                .outline()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.picked.extend(all.iter().copied());
                                    cx.notify();
                                })),
                        )
                        .child(
                            Button::new("man-none")
                                .label(tr!("spec.man_none"))
                                .xsmall()
                                .outline()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.picked.retain(|ix| !none.contains(ix));
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div().w_full().h(height).child(
                        uniform_list(
                            "man-options",
                            shown.len(),
                            cx.processor(move |this, range: Range<usize>, _, cx| {
                                shown[range]
                                    .iter()
                                    .filter_map(|ix| this.row(*ix, cx))
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&self.scroll)
                        .size_full(),
                    ),
                )
            })
            .children(
                gone.into_iter()
                    .chain([tr!("spec.man_note")])
                    .map(|text| div().text_xs().text_color(muted).child(text)),
            )
    }
}

impl Render for ManImport {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, warning, mono) = (
            theme.muted_foreground,
            theme.warning,
            theme.mono_font_family.clone(),
        );
        let fetching = self.fetching.is_some();
        let results = self.page.clone().map(|page| self.results(&page, cx));
        v_flex()
            .gap_3()
            .child(
                label(tr!("spec.man_program"), cx).child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .child(Input::new(&self.program).font_family(mono.clone())),
                        )
                        .child(
                            Button::new("man-fetch")
                                .primary()
                                .label(tr!("spec.man_fetch"))
                                .disabled(fetching)
                                .on_click(cx.listener(|this, _, _, cx| this.fetch(cx))),
                        ),
                ),
            )
            .child(
                label(tr!("spec.man_paste"), cx)
                    .child(Textarea::new(&self.paste).font_family(mono))
                    .child(
                        h_flex().child(
                            Button::new("man-parse")
                                .label(tr!("spec.man_parse"))
                                .xsmall()
                                .outline()
                                .on_click(cx.listener(|this, _, _, cx| this.parse_pasted(cx))),
                        ),
                    ),
            )
            .when(fetching, |el| {
                el.child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(tr!("spec.man_fetching")),
                )
            })
            .when_some(self.message.clone(), |el, message| {
                el.child(div().text_sm().text_color(warning).child(message))
            })
            .children(results)
    }
}

/// `git commit` → `git-commit`. man'e seçenek ya da yol olarak geçebilecek adlar geçersizdir.
fn page_name(program: &str) -> Option<String> {
    let name = program.split_whitespace().collect::<Vec<_>>().join("-");
    let valid = name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.+@".contains(c));
    valid.then_some(name)
}

/// Sayfanın düz metni. Geniş satır istenir; böylece açıklamalar sütunlara bölünmez.
fn man_text(page: &str) -> Option<String> {
    let run = |flags: &[&str]| {
        let out = Command::new("man")
            .args(flags)
            .args(["-P", "cat", page])
            // Başlıkları tanıyabilmek için sayfanın İngilizcesi okunur.
            .env("LC_ALL", "C.UTF-8")
            .env("MANWIDTH", "1000")
            .env_remove("MANOPT")
            .env_remove("MANROFFOPT")
            .env_remove("MAN_KEEP_FORMATTING")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        (out.status.success() && !text.trim().is_empty()).then_some(text)
    };
    // Bu seçenekler man-db'ye özgüdür; başka man'de yalın çağrı denenir.
    run(&["--no-hyphenation", "--no-justification"]).or_else(|| run(&[]))
}

#[cfg(test)]
mod tests {
    use super::page_name;

    #[test]
    fn page_names_are_safe() {
        assert_eq!(page_name(" git  commit ").as_deref(), Some("git-commit"));
        assert_eq!(page_name("g++").as_deref(), Some("g++"));
        for bad in ["", "-P", "a;b", "../x", "/etc/passwd", "a$(b)"] {
            assert_eq!(page_name(bad), None, "{bad}");
        }
    }
}
