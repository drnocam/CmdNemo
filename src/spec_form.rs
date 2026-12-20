//! Parametrik kod tanımının görsel düzenleyicisi. Tanımın tamamı taslaktadır; aynı
//! anda yalnız bir öğenin (grup, seçenek, kural…) alanları açıktır.

use std::collections::{BTreeMap, BTreeSet};

use cmd_builder_core::{CommandSpec, Opt, Place, Rule, Select, SpecTemplate, Text, Warning};
use gpui_kit::{
    assets::IconName as Lucide,
    component::{
        ActiveTheme as _, Disableable as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        popover::Popover,
        switch::Switch,
        tab::{Tab, TabBar},
        tag::Tag,
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};

use crate::{
    i18n::{self, LANGUAGES, tr},
    library::Library,
    template,
    ui::label,
};

/// Seçenek listesinde bir kerede gösterilen satır.
const PICK_LIMIT: usize = 60;

pub struct SpecFormChanged;

/// Alanları açık olan öğe.
#[derive(Clone, Debug, PartialEq)]
enum Open {
    Group(String),
    Option(String),
    Rule(usize),
    Warning(usize),
    Template(usize),
}

/// Metin alanı; `Open` öğesine ya da tanımın kendisine yazar.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Field {
    Program,
    Name,
    Help,
    Tags,
    GroupLabel,
    Short,
    Long,
    Arg,
    OptLabel,
    OptHelp,
    OptNote,
    Reason,
    WarningText,
    TemplateName,
    TemplateHelp,
    /// Kalıptaki yer tutucunun değeri.
    Value(String),
}

/// Açık öğedeki seçenek kimliği listeleri.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ids {
    RuleWhen,
    RuleDisable,
    RuleRequire,
    WarningWhen,
    WarningUnless,
    TemplateSelect,
}

pub struct SpecForm {
    library: Entity<Library>,
    draft: CommandSpec,
    /// Henüz kaydedilmemiş tanım: kimliği komut adını izler.
    fresh: bool,
    /// Düzenlenen metinlerin dili; arayüz dilinden ayrı seçilebilir.
    lang: &'static str,
    open: Option<Open>,
    folded: BTreeSet<String>,
    fields: BTreeMap<Field, (Entity<InputState>, Subscription)>,
    search: Entity<InputState>,
    _search: Subscription,
}

impl EventEmitter<SpecFormChanged> for SpecForm {}

impl SpecForm {
    pub fn new(library: Entity<Library>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder(tr!("spec.man_filter")));
        let _search = cx.subscribe(&search, |_: &mut Self, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            library,
            draft: CommandSpec::default(),
            fresh: false,
            lang: i18n::current(cx),
            open: None,
            folded: BTreeSet::new(),
            fields: BTreeMap::new(),
            search,
            _search,
        }
    }

    pub fn draft(&self) -> &CommandSpec {
        &self.draft
    }

    pub fn load(
        &mut self,
        draft: CommandSpec,
        fresh: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if draft.id != self.draft.id {
            self.folded.clear();
        }
        self.draft = draft;
        self.fresh = fresh;
        self.open = None;
        self.rebuild(window, cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(SpecFormChanged);
        cx.notify();
    }

    fn toggle_open(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        self.open = (self.open.as_ref() != Some(&open)).then_some(open);
        self.rebuild(window, cx);
    }

    /// Açar ve ilk alanına odaklanır; yeni eklenen öğeler için.
    fn open_new(&mut self, open: Open, first: Field, window: &mut Window, cx: &mut Context<Self>) {
        self.open = Some(open);
        self.rebuild(window, cx);
        if let Some((input, _)) = self.fields.get(&first) {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        self.changed(cx);
    }

    /// Metin alanlarını tanımdan ve açık öğeden yeniden kurar.
    fn rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut wanted = vec![Field::Program, Field::Name, Field::Help, Field::Tags];
        match &self.open {
            None => {}
            Some(Open::Group(_)) => wanted.push(Field::GroupLabel),
            Some(Open::Option(_)) => wanted.extend([
                Field::Short,
                Field::Long,
                Field::Arg,
                Field::OptLabel,
                Field::OptHelp,
                Field::OptNote,
            ]),
            Some(Open::Rule(_)) => wanted.push(Field::Reason),
            Some(Open::Warning(_)) => wanted.push(Field::WarningText),
            Some(Open::Template(ix)) => {
                wanted.extend([Field::TemplateName, Field::TemplateHelp]);
                wanted.extend(self.value_names(*ix).into_iter().map(Field::Value));
            }
        }
        self.fields = wanted
            .into_iter()
            .map(|field| {
                let value = self.read_field(&field);
                let hint = self.placeholder(&field);
                let input = cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(hint)
                        .default_value(value)
                });
                let target = field.clone();
                let changes = cx.subscribe(
                    &input,
                    move |this: &mut Self, input, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            let text = input.read(cx).value().to_string();
                            if this.read_field(&target) != text {
                                this.write_field(&target, &text, cx);
                                this.changed(cx);
                            }
                        }
                    },
                );
                (field, (input, changes))
            })
            .collect();
        cx.notify();
    }

    /// Kalıpta seçili seçeneklerin yer tutucuları.
    fn value_names(&self, ix: usize) -> Vec<String> {
        let Some(template) = self.draft.templates.get(ix) else {
            return Vec::new();
        };
        let mut names = Vec::new();
        for option in &self.draft.options {
            if template.select.contains(&option.id) {
                for name in template::names(&option.arg) {
                    let name = name.to_string();
                    if !names.contains(&name) {
                        names.push(name);
                    }
                }
            }
        }
        names
    }

    fn open_option(&self) -> Option<&Opt> {
        match &self.open {
            Some(Open::Option(id)) => self.draft.option(id),
            _ => None,
        }
    }

    fn open_option_mut(&mut self) -> Option<&mut Opt> {
        let Some(Open::Option(id)) = &self.open else {
            return None;
        };
        self.draft.options.iter_mut().find(|opt| opt.id == *id)
    }

    /// Dile göre değişen alanın metni.
    fn text_of(&self, field: &Field) -> Option<&Text> {
        match (field, &self.open) {
            (Field::Name, _) => Some(&self.draft.name),
            (Field::Help, _) => Some(&self.draft.help),
            (Field::GroupLabel, Some(Open::Group(id))) => self
                .draft
                .groups
                .iter()
                .find(|group| group.id == *id)
                .map(|group| &group.label),
            (Field::OptLabel, _) => self.open_option().map(|opt| &opt.label),
            (Field::OptHelp, _) => self.open_option().map(|opt| &opt.help),
            (Field::OptNote, _) => self.open_option().map(|opt| &opt.note),
            (Field::Reason, Some(Open::Rule(ix))) => {
                self.draft.rules.get(*ix).map(|rule| &rule.reason)
            }
            (Field::WarningText, Some(Open::Warning(ix))) => {
                self.draft.warnings.get(*ix).map(|warning| &warning.text)
            }
            (Field::TemplateName, Some(Open::Template(ix))) => {
                self.draft.templates.get(*ix).map(|item| &item.name)
            }
            (Field::TemplateHelp, Some(Open::Template(ix))) => {
                self.draft.templates.get(*ix).map(|item| &item.help)
            }
            _ => None,
        }
    }

    fn read_field(&self, field: &Field) -> String {
        if let Some(text) = self.text_of(field) {
            return text.exact(self.lang).to_string();
        }
        match (field, &self.open) {
            (Field::Program, _) => Some(self.draft.program.clone()),
            (Field::Tags, _) => Some(self.draft.tags.join(", ")),
            (Field::Short, _) => self.open_option().map(|opt| opt.short.clone()),
            (Field::Long, _) => self.open_option().map(|opt| opt.long.clone()),
            (Field::Arg, _) => self.open_option().map(|opt| opt.arg.clone()),
            (Field::Value(name), Some(Open::Template(ix))) => self
                .draft
                .templates
                .get(*ix)
                .and_then(|item| item.values.get(name).cloned()),
            _ => None,
        }
        .unwrap_or_default()
    }

    /// Bu dilde boşsa öbür dildeki metin soluk görünür.
    fn placeholder(&self, field: &Field) -> SharedString {
        match field {
            Field::Program => tr!("spec.f_program_hint"),
            Field::Tags => tr!("spec.f_tags_hint"),
            Field::Short => "-f".into(),
            Field::Long => "--file".into(),
            Field::Arg => tr!("spec.f_arg_hint"),
            field => self
                .text_of(field)
                .map(|text| text.get(self.lang).to_string().into())
                .unwrap_or_default(),
        }
    }

    fn write_field(&mut self, field: &Field, value: &str, cx: &App) {
        let lang = self.lang;
        let langs: Vec<&str> = LANGUAGES.iter().map(|(code, _)| *code).collect();
        let set = |text: &mut Text| text.set(lang, value, &langs);
        let flag = value.trim().to_string();
        match (field, self.open.clone()) {
            (Field::Program, _) => {
                self.draft.program = flag;
                if self.fresh {
                    self.draft.id = self
                        .library
                        .read(cx)
                        .fresh_spec_id(&CommandSpec::id_for(&self.draft.program));
                }
            }
            (Field::Name, _) => set(&mut self.draft.name),
            (Field::Help, _) => set(&mut self.draft.help),
            (Field::Tags, _) => {
                self.draft.tags = value
                    .split(',')
                    .map(|tag| tag.trim().to_string())
                    .filter(|tag| !tag.is_empty())
                    .collect();
            }
            (Field::GroupLabel, Some(Open::Group(id))) => {
                if let Some(group) = self.draft.groups.iter_mut().find(|group| group.id == id) {
                    set(&mut group.label);
                }
            }
            (Field::Reason, Some(Open::Rule(ix))) => {
                if let Some(rule) = self.draft.rules.get_mut(ix) {
                    set(&mut rule.reason);
                }
            }
            (Field::WarningText, Some(Open::Warning(ix))) => {
                if let Some(warning) = self.draft.warnings.get_mut(ix) {
                    set(&mut warning.text);
                }
            }
            (field, Some(Open::Template(ix))) => {
                let Some(item) = self.draft.templates.get_mut(ix) else {
                    return;
                };
                match field {
                    Field::TemplateName => set(&mut item.name),
                    Field::TemplateHelp => set(&mut item.help),
                    Field::Value(name) if value.is_empty() => {
                        item.values.remove(name);
                    }
                    Field::Value(name) => {
                        item.values.insert(name.clone(), value.to_string());
                    }
                    _ => {}
                }
            }
            (field, _) => {
                let Some(option) = self.open_option_mut() else {
                    return;
                };
                match field {
                    Field::Short => {
                        option.short = flag;
                        if option.place == Place::Cluster && !can_cluster(option) {
                            option.place = Place::Middle;
                        }
                    }
                    Field::Long => option.long = flag,
                    Field::Arg => option.arg = flag,
                    Field::OptLabel => set(&mut option.label),
                    Field::OptHelp => set(&mut option.help),
                    Field::OptNote => set(&mut option.note),
                    _ => {}
                }
            }
        }
    }

    fn ids(&mut self, list: Ids) -> Option<&mut Vec<String>> {
        let draft = &mut self.draft;
        match (list, &self.open) {
            (Ids::RuleWhen, Some(Open::Rule(ix))) => draft.rules.get_mut(*ix).map(|r| &mut r.when),
            (Ids::RuleDisable, Some(Open::Rule(ix))) => {
                draft.rules.get_mut(*ix).map(|r| &mut r.disable)
            }
            (Ids::RuleRequire, Some(Open::Rule(ix))) => {
                draft.rules.get_mut(*ix).map(|r| &mut r.require)
            }
            (Ids::WarningWhen, Some(Open::Warning(ix))) => {
                draft.warnings.get_mut(*ix).map(|w| &mut w.when)
            }
            (Ids::WarningUnless, Some(Open::Warning(ix))) => {
                draft.warnings.get_mut(*ix).map(|w| &mut w.unless)
            }
            (Ids::TemplateSelect, Some(Open::Template(ix))) => {
                draft.templates.get_mut(*ix).map(|t| &mut t.select)
            }
            _ => None,
        }
    }

    fn toggle_id(&mut self, list: Ids, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(ids) = self.ids(list) {
            if ids.iter().any(|known| known == id) {
                ids.retain(|known| known != id);
            } else {
                ids.push(id.to_string());
            }
        }
        // Kalıbın değer alanları seçime bağlıdır.
        if list == Ids::TemplateSelect {
            self.rebuild(window, cx);
        }
        self.changed(cx);
    }

    /// Başta seçili gelme; tek seçimli grupta yalnız biri olabilir.
    fn set_default(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        let Some(group) = self.draft.option(id).map(|opt| opt.group.clone()) else {
            return;
        };
        let one = self
            .draft
            .groups
            .iter()
            .any(|known| known.id == group && known.select == Select::One);
        let peers: Vec<String> = self
            .draft
            .options_in(&group)
            .map(|opt| opt.id.clone())
            .collect();
        self.draft
            .defaults
            .retain(|known| known != id && !(on && one && peers.contains(known)));
        if on {
            self.draft.defaults.push(id.to_string());
        }
        self.changed(cx);
    }

    /// Tek seçimliye dönen grupta ilk varsayılan kalır.
    fn set_select(&mut self, id: &str, select: Select, cx: &mut Context<Self>) {
        if let Some(group) = self.draft.groups.iter_mut().find(|group| group.id == id) {
            group.select = select;
        }
        let first = self
            .draft
            .options_in(id)
            .map(|opt| opt.id.clone())
            .find(|opt| self.draft.defaults.contains(opt));
        match first {
            Some(first) if select == Select::One => self.set_default(&first, true, cx),
            _ => self.changed(cx),
        }
    }

    fn add_option(&mut self, group: &str, window: &mut Window, cx: &mut Context<Self>) {
        let ix = self.draft.add_option(Opt {
            group: group.to_string(),
            ..Opt::default()
        });
        let id = self.draft.options[ix].id.clone();
        self.folded.remove(group);
        self.open_new(Open::Option(id), Field::Short, window, cx);
    }

    fn remove(&mut self, open: Open, window: &mut Window, cx: &mut Context<Self>) {
        match open {
            Open::Group(id) => self.draft.remove_group(&id),
            Open::Option(id) => self.draft.remove_option(&id),
            Open::Rule(ix) => drop(self.draft.rules.remove(ix)),
            Open::Warning(ix) => drop(self.draft.warnings.remove(ix)),
            Open::Template(ix) => drop(self.draft.templates.remove(ix)),
        }
        // Sıra numaraları kaydı; açık öğe başka bir öğeyi göstermesin.
        self.open = None;
        self.rebuild(window, cx);
        self.changed(cx);
    }

    // ---- Çizim ----

    fn input(&self, field: Field, title: SharedString, cx: &App) -> Div {
        let mono = matches!(
            field,
            Field::Program | Field::Short | Field::Long | Field::Arg | Field::Value(_)
        );
        let font = cx.theme().mono_font_family.clone();
        label(title, cx)
            .flex_1()
            .min_w_0()
            .children(self.fields.get(&field).map(|(input, _)| {
                Input::new(input)
                    .small()
                    .when(mono, |el| el.font_family(font))
            }))
    }

    fn general(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(self.input(Field::Program, tr!("spec.f_program"), cx))
                    .child(self.input(Field::Name, tr!("spec.f_name"), cx)),
            )
            .child(self.input(Field::Help, tr!("spec.f_help"), cx))
            .child(self.input(Field::Tags, tr!("spec.f_tags"), cx))
            .child(
                Switch::new("form-sudo")
                    .small()
                    .checked(self.draft.sudo)
                    .label(tr!("spec.f_sudo"))
                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                        this.draft.sudo = *on;
                        if !on {
                            for warning in &mut this.draft.warnings {
                                warning.when.retain(|id| id != "sudo");
                                warning.unless.retain(|id| id != "sudo");
                            }
                        }
                        this.changed(cx);
                    })),
            )
    }

    /// Metin alanlarının dili.
    fn lang_tabs(&self, cx: &mut Context<Self>) -> Div {
        let selected = LANGUAGES.iter().position(|(code, _)| *code == self.lang);
        h_flex()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr!("spec.f_lang")),
            )
            .child(
                TabBar::new("form-lang")
                    .segmented()
                    .xsmall()
                    .selected_index(selected.unwrap_or_default())
                    .children(LANGUAGES.iter().map(|(_, name)| Tab::new().label(*name)))
                    .on_click(cx.listener(|this, ix: &usize, window, cx| {
                        this.lang = LANGUAGES[*ix].0;
                        this.rebuild(window, cx);
                    })),
            )
    }

    fn group_card(&self, ix: usize, cx: &mut Context<Self>) -> Div {
        let group = &self.draft.groups[ix];
        let id = group.id.clone();
        let open = Open::Group(id.clone());
        let active = self.open.as_ref() == Some(&open);
        let folded = self.folded.contains(&id);
        let count = self.draft.options_in(&id).count();
        let last = ix + 1 == self.draft.groups.len();
        let title = named(&group.label, self.lang);
        let (fold_id, add_id) = (id.clone(), id.clone());
        let head = h_flex()
            .gap_1()
            .child(self.icon_button(
                format!("fold-{id}"),
                if folded {
                    Lucide::ChevronRight
                } else {
                    Lucide::ChevronDown
                },
                tr!("spec.f_group"),
                move |this, _, cx| {
                    if !this.folded.remove(&fold_id) {
                        this.folded.insert(fold_id.clone());
                    }
                    cx.notify();
                },
                cx,
            ))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title),
            )
            .child(Tag::secondary().small().child(count.to_string()))
            .when(group.required, |el| {
                el.child(
                    Tag::warning()
                        .outline()
                        .small()
                        .child(tr!("builder.required")),
                )
            })
            .child(div().flex_1())
            .child(self.edit_button(open.clone(), format!("group-{id}"), cx))
            .child(
                self.move_button(format!("group-up-{id}"), true, ix == 0, cx, {
                    move |this| this.draft.groups.swap(ix, ix - 1)
                }),
            )
            .child(
                self.move_button(format!("group-down-{id}"), false, last, cx, {
                    move |this| this.draft.groups.swap(ix, ix + 1)
                }),
            )
            .child(self.remove_button(open, format!("group-{id}"), cx));
        let rows: Vec<Div> = if folded {
            Vec::new()
        } else {
            let ids: Vec<String> = self
                .draft
                .options_in(&id)
                .map(|opt| opt.id.clone())
                .collect();
            let len = ids.len();
            ids.into_iter()
                .enumerate()
                .filter_map(|(at, opt)| self.option_row(&opt, at == 0, at + 1 == len, cx))
                .collect()
        };
        card(cx)
            .child(head)
            .when(active, |el| el.child(self.group_fields(&id, cx)))
            .children(rows)
            .when(!folded, |el| {
                el.child(
                    h_flex().child(
                        Button::new(SharedString::from(format!("add-option-{add_id}")))
                            .icon(Lucide::Plus)
                            .label(tr!("spec.f_add_option"))
                            .xsmall()
                            .ghost()
                            .tab_stop(false)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.add_option(&add_id, window, cx);
                            })),
                    ),
                )
            })
    }

    fn group_fields(&self, id: &str, cx: &mut Context<Self>) -> Div {
        let Some(group) = self.draft.groups.iter().find(|group| group.id == id) else {
            return div();
        };
        let (select_id, required_id) = (id.to_string(), id.to_string());
        inset(cx)
            .child(self.input(Field::GroupLabel, tr!("spec.f_group_label"), cx))
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        TabBar::new("group-select")
                            .segmented()
                            .xsmall()
                            .selected_index(usize::from(group.select == Select::One))
                            .child(Tab::new().label(tr!("spec.f_many")))
                            .child(Tab::new().label(tr!("spec.f_one")))
                            .on_click(cx.listener(move |this, ix: &usize, _, cx| {
                                let select = if *ix == 1 { Select::One } else { Select::Many };
                                this.set_select(&select_id, select, cx);
                            })),
                    )
                    .child(
                        Checkbox::new("group-required")
                            .checked(group.required)
                            .label(tr!("spec.f_required"))
                            .on_click(cx.listener(move |this, on: &bool, _, cx| {
                                let groups = &mut this.draft.groups;
                                if let Some(group) =
                                    groups.iter_mut().find(|group| group.id == required_id)
                                {
                                    group.required = *on;
                                }
                                this.changed(cx);
                            })),
                    ),
            )
    }

    fn option_row(&self, id: &str, first: bool, last: bool, cx: &mut Context<Self>) -> Option<Div> {
        let option = self.draft.option(id)?;
        let open = Open::Option(id.to_string());
        let active = self.open.as_ref() == Some(&open);
        let on = self.draft.defaults.iter().any(|known| known == id);
        let theme = cx.theme();
        let (muted, mono) = (theme.muted_foreground, theme.mono_font_family.clone());
        let (default_id, up_id, down_id) = (id.to_string(), id.to_string(), id.to_string());
        let click = open.clone();
        let row = h_flex()
            .gap_2()
            .child(
                Checkbox::new(SharedString::from(format!("default-{id}")))
                    .checked(on)
                    .tooltip(tr!("spec.f_default"))
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        this.set_default(&default_id, *on, cx);
                    })),
            )
            .child(
                h_flex()
                    .id(SharedString::from(format!("option-{id}")))
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .cursor_pointer()
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .font_family(mono)
                            .text_color(muted)
                            .child(option.flags()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .child(named(&option.label, self.lang)),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_open(click.clone(), window, cx);
                    })),
            )
            .child(
                h_flex()
                    .flex_none()
                    .child(self.edit_button(open.clone(), format!("option-{id}"), cx))
                    .child(self.move_button(
                        format!("option-up-{id}"),
                        true,
                        first,
                        cx,
                        move |this| this.draft.move_option(&up_id, true),
                    ))
                    .child(self.move_button(
                        format!("option-down-{id}"),
                        false,
                        last,
                        cx,
                        move |this| this.draft.move_option(&down_id, false),
                    ))
                    .child(self.remove_button(open, format!("option-{id}"), cx)),
            );
        Some(
            v_flex()
                .gap_1()
                .child(row)
                .when(active, |el| el.child(self.option_fields(option, cx))),
        )
    }

    fn option_fields(&self, option: &Opt, cx: &mut Context<Self>) -> Div {
        let places = [
            (Place::Cluster, tr!("spec.f_place_cluster")),
            (Place::Middle, tr!("spec.f_place_middle")),
            (Place::Tail, tr!("spec.f_place_tail")),
        ];
        let place_buttons = places.into_iter().enumerate().map(|(ix, (place, text))| {
            choice(("place", ix), text, option.place == place)
                .disabled(place == Place::Cluster && !can_cluster(option))
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(option) = this.open_option_mut() {
                        option.place = place;
                    }
                    this.changed(cx);
                }))
        });
        let places = h_flex().gap_1().flex_wrap().children(place_buttons);
        let groups: Vec<Button> = self
            .draft
            .groups
            .iter()
            .enumerate()
            .map(|(ix, group)| {
                let id = group.id.clone();
                choice(
                    ("move-to", ix),
                    named(&group.label, self.lang),
                    group.id == option.group,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(option) = this.open_option_mut() {
                        option.group = id.clone();
                    }
                    this.folded.remove(&id);
                    this.changed(cx);
                }))
            })
            .collect();
        inset(cx)
            .child(
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(self.input(Field::Short, tr!("spec.f_short"), cx))
                    .child(self.input(Field::Long, tr!("spec.f_long"), cx))
                    .child(
                        self.input(Field::Arg, tr!("spec.f_arg"), cx)
                            .flex_basis(relative(0.25)),
                    ),
            )
            .child(self.input(Field::OptLabel, tr!("spec.f_label"), cx))
            .child(self.input(Field::OptHelp, tr!("spec.f_help"), cx))
            .child(self.input(Field::OptNote, tr!("spec.f_note"), cx))
            .child(label(tr!("spec.f_place"), cx).child(places))
            .when(groups.len() > 1, |el| {
                el.child(
                    label(tr!("spec.f_move_to"), cx)
                        .child(h_flex().gap_1().flex_wrap().children(groups)),
                )
            })
    }

    /// Kural, uyarı ve kalıp satırı; açıksa altında alanları.
    fn item_card(
        &self,
        open: Open,
        key: String,
        title: String,
        fields: impl FnOnce(&Self, &mut Context<Self>) -> Div,
        cx: &mut Context<Self>,
    ) -> Div {
        let active = self.open.as_ref() == Some(&open);
        let click = open.clone();
        card(cx)
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        div()
                            .id(SharedString::from(format!("item-{key}")))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .cursor_pointer()
                            .child(title)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.toggle_open(click.clone(), window, cx);
                            })),
                    )
                    .child(self.edit_button(open.clone(), key.clone(), cx))
                    .child(self.remove_button(open, key, cx)),
            )
            .when(active, |el| el.child(fields(self, cx)))
    }

    /// `-a, -b → -c` gibi kısa özet.
    fn names(&self, ids: &[String]) -> String {
        ids.iter()
            .map(|id| self.option_name(id))
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn option_name(&self, id: &str) -> String {
        match self.draft.option(id) {
            Some(option) if option.short.is_empty() && option.long.is_empty() => {
                named(&option.label, self.lang)
            }
            Some(option) if !option.short.is_empty() => option.short.clone(),
            Some(option) => option.long.clone(),
            None => id.to_string(),
        }
    }

    fn rules(&self, cx: &mut Context<Self>) -> Div {
        let mut list = v_flex().gap_2();
        for (ix, rule) in self.draft.rules.iter().enumerate() {
            let title = format!(
                "{} → {}",
                self.names(&rule.when),
                self.names(&[rule.disable.clone(), rule.require.clone()].concat())
            );
            let rule = rule.clone();
            list = list.child(self.item_card(
                Open::Rule(ix),
                format!("rule-{ix}"),
                title,
                move |this, cx| {
                    inset(cx)
                        .child(this.picker(Ids::RuleWhen, tr!("spec.f_when"), &rule.when, cx))
                        .child(this.picker(
                            Ids::RuleDisable,
                            tr!("spec.f_disable"),
                            &rule.disable,
                            cx,
                        ))
                        .child(this.picker(
                            Ids::RuleRequire,
                            tr!("spec.f_require"),
                            &rule.require,
                            cx,
                        ))
                        .child(this.input(Field::Reason, tr!("spec.f_reason"), cx))
                },
                cx,
            ));
        }
        list
    }

    fn warnings(&self, cx: &mut Context<Self>) -> Div {
        let mut list = v_flex().gap_2();
        for (ix, warning) in self.draft.warnings.iter().enumerate() {
            let title = named(&warning.text, self.lang);
            let warning = warning.clone();
            list = list.child(self.item_card(
                Open::Warning(ix),
                format!("warning-{ix}"),
                title,
                move |this, cx| {
                    inset(cx)
                        .child(this.input(Field::WarningText, tr!("spec.f_text"), cx))
                        .child(this.picker(Ids::WarningWhen, tr!("spec.f_when"), &warning.when, cx))
                        .child(this.picker(
                            Ids::WarningUnless,
                            tr!("spec.f_unless"),
                            &warning.unless,
                            cx,
                        ))
                },
                cx,
            ));
        }
        list
    }

    fn templates(&self, cx: &mut Context<Self>) -> Div {
        let mut list = v_flex().gap_2();
        for (ix, item) in self.draft.templates.iter().enumerate() {
            let title = named(&item.name, self.lang);
            let item = item.clone();
            list = list.child(self.item_card(
                Open::Template(ix),
                format!("template-{ix}"),
                title,
                move |this, cx| {
                    let command = this.draft.build(&this.draft.template_state(&item));
                    let values: Vec<Div> = this
                        .value_names(ix)
                        .into_iter()
                        .map(|name| {
                            let title = tr!("spec.f_value", name = name);
                            this.input(Field::Value(name), title, cx)
                        })
                        .collect();
                    inset(cx)
                        .child(this.input(Field::TemplateName, tr!("spec.f_name"), cx))
                        .child(this.input(Field::TemplateHelp, tr!("spec.f_help"), cx))
                        .child(this.picker(
                            Ids::TemplateSelect,
                            tr!("spec.f_select"),
                            &item.select,
                            cx,
                        ))
                        .children(values)
                        .child(crate::builder::param::command_text(&command, cx))
                },
                cx,
            ));
        }
        list
    }

    /// Seçili seçenekler (tıklanınca çıkar) ve aramalı ekleme listesi.
    fn picker(
        &self,
        list: Ids,
        title: SharedString,
        selected: &[String],
        cx: &mut Context<Self>,
    ) -> Div {
        let chips: Vec<Button> = selected
            .iter()
            .enumerate()
            .map(|(ix, id)| {
                let target = id.clone();
                Button::new(SharedString::from(format!("chip-{list:?}-{ix}")))
                    .label(self.option_name(id))
                    .icon(Lucide::X)
                    .xsmall()
                    .outline()
                    .tab_stop(false)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_id(list, &target, window, cx);
                    }))
            })
            .collect();
        let warning = matches!(list, Ids::WarningWhen | Ids::WarningUnless);
        let mut options: Vec<(String, String)> = self
            .draft
            .options
            .iter()
            .map(|opt| {
                let text = format!("{}  {}", opt.flags(), named(&opt.label, self.lang));
                (opt.id.clone(), text)
            })
            .collect();
        if warning && self.draft.sudo {
            options.insert(0, ("sudo".into(), "sudo".into()));
        }
        let selected = selected.to_vec();
        let (this, search) = (cx.entity(), self.search.clone());
        let add = Popover::new(SharedString::from(format!("pick-{list:?}")))
            .anchor(Anchor::TopLeft)
            .trigger(
                Button::new(SharedString::from(format!("pick-btn-{list:?}")))
                    .icon(Lucide::Plus)
                    .xsmall()
                    .outline()
                    .tooltip(title.clone()),
            )
            .content(move |_, _, cx| {
                let query = search.read(cx).value().to_lowercase();
                let rows: Vec<Checkbox> = options
                    .iter()
                    .filter(|(_, text)| text.to_lowercase().contains(query.trim()))
                    .take(PICK_LIMIT)
                    .map(|(id, text)| {
                        let (this, target) = (this.clone(), id.clone());
                        Checkbox::new(SharedString::from(format!("pick-{list:?}-{id}")))
                            .checked(selected.contains(id))
                            .label(text.clone())
                            .on_click(move |_, window, cx| {
                                this.update(cx, |this, cx| {
                                    this.toggle_id(list, &target, window, cx)
                                });
                            })
                    })
                    .collect();
                v_flex()
                    .w(px(340.))
                    .gap_2()
                    .child(Input::new(&search).small())
                    .child(
                        v_flex()
                            .id("pick-list")
                            .max_h(px(260.))
                            .overflow_y_scroll()
                            .gap_1()
                            .children(rows),
                    )
            });
        label(title, cx).child(h_flex().gap_1().flex_wrap().children(chips).child(add))
    }

    fn icon_button(
        &self,
        id: String,
        icon: Lucide,
        tooltip: SharedString,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Button {
        Button::new(SharedString::from(id))
            .icon(Icon::new(icon))
            .xsmall()
            .ghost()
            .tab_stop(false)
            .tooltip(tooltip)
            .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
    }

    fn edit_button(&self, open: Open, key: String, cx: &mut Context<Self>) -> Button {
        let active = self.open.as_ref() == Some(&open);
        let (icon, tip) = if active {
            (Lucide::ChevronUp, tr!("spec.f_done"))
        } else {
            (Lucide::Pencil, tr!("spec.f_edit"))
        };
        self.icon_button(
            format!("edit-{key}"),
            icon,
            tip,
            move |this, window, cx| this.toggle_open(open.clone(), window, cx),
            cx,
        )
    }

    fn remove_button(&self, open: Open, key: String, cx: &mut Context<Self>) -> Button {
        self.icon_button(
            format!("remove-{key}"),
            Lucide::Trash,
            tr!("spec.delete"),
            move |this, window, cx| this.remove(open.clone(), window, cx),
            cx,
        )
    }

    fn move_button(
        &self,
        id: String,
        up: bool,
        disabled: bool,
        cx: &mut Context<Self>,
        shift: impl Fn(&mut Self) + 'static,
    ) -> Button {
        let (icon, tip) = if up {
            (Lucide::ArrowUp, tr!("spec.up"))
        } else {
            (Lucide::ArrowDown, tr!("spec.down"))
        };
        self.icon_button(
            id,
            icon,
            tip,
            move |this, _, cx| {
                shift(this);
                this.changed(cx);
            },
            cx,
        )
        .disabled(disabled)
    }
}

impl Render for SpecForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let groups: Vec<Div> = (0..self.draft.groups.len())
            .map(|ix| self.group_card(ix, cx))
            .collect();
        let add_group = add_button("add-group", tr!("spec.f_add_group")).on_click(cx.listener(
            |this, _, window, cx| {
                let ix = this.draft.add_group(Text::default());
                let id = this.draft.groups[ix].id.clone();
                this.open_new(Open::Group(id), Field::GroupLabel, window, cx);
            },
        ));
        let add_rule = add_button("add-rule", tr!("spec.f_add_rule")).on_click(cx.listener(
            |this, _, window, cx| {
                this.draft.rules.push(Rule::default());
                let open = Open::Rule(this.draft.rules.len() - 1);
                this.open_new(open, Field::Reason, window, cx);
            },
        ));
        let add_warning = add_button("add-warning", tr!("spec.f_add_warning")).on_click(
            cx.listener(|this, _, window, cx| {
                this.draft.warnings.push(Warning::default());
                let open = Open::Warning(this.draft.warnings.len() - 1);
                this.open_new(open, Field::WarningText, window, cx);
            }),
        );
        let add_template = add_button("add-template", tr!("spec.f_add_template")).on_click(
            cx.listener(|this, _, window, cx| {
                // Varsayılan seçim iyi bir başlangıçtır.
                this.draft.templates.push(SpecTemplate {
                    select: this.draft.defaults.clone(),
                    ..SpecTemplate::default()
                });
                let open = Open::Template(this.draft.templates.len() - 1);
                this.open_new(open, Field::TemplateName, window, cx);
            }),
        );
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .child(heading(tr!("spec.f_general")))
                    .child(self.lang_tabs(cx)),
            )
            .child(self.general(cx))
            .child(section(tr!("spec.f_groups"), None, add_group, cx))
            .children(groups)
            .child(section(
                tr!("spec.f_rules"),
                Some(tr!("spec.f_rules_hint")),
                add_rule,
                cx,
            ))
            .child(self.rules(cx))
            .child(section(
                tr!("spec.f_warnings"),
                Some(tr!("spec.f_warnings_hint")),
                add_warning,
                cx,
            ))
            .child(self.warnings(cx))
            .child(section(
                tr!("spec.f_templates"),
                Some(tr!("spec.f_templates_hint")),
                add_template,
                cx,
            ))
            .child(self.templates(cx))
    }
}

/// Kümeye yalnız `-x` biçimindeki kısa bayrak girer.
fn can_cluster(option: &Opt) -> bool {
    option.short.starts_with('-') && option.short.chars().count() == 2
}

/// Boş metin yerine "Adsız".
fn named(text: &Text, lang: &str) -> String {
    match text.get(lang) {
        "" => tr!("spec.f_unnamed").to_string(),
        text => text.to_string(),
    }
}

fn choice(id: impl Into<ElementId>, text: impl Into<SharedString>, active: bool) -> Button {
    Button::new(id)
        .label(text)
        .xsmall()
        .tab_stop(false)
        .map(|b| if active { b.primary() } else { b.outline() })
}

fn add_button(id: &'static str, text: SharedString) -> Button {
    Button::new(id)
        .icon(Lucide::Plus)
        .label(text)
        .xsmall()
        .outline()
        .tab_stop(false)
}

fn heading(text: SharedString) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(text)
}

fn section(title: SharedString, hint: Option<SharedString>, add: Button, cx: &App) -> Div {
    h_flex()
        .pt_2()
        .gap_2()
        .child(heading(title).flex_none())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .children(hint),
        )
        .child(add)
}

fn card(cx: &App) -> Div {
    v_flex()
        .w_full()
        .gap_1()
        .p_2()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
}

/// Açık öğenin alanları.
fn inset(cx: &App) -> Div {
    v_flex()
        .gap_2()
        .p_2()
        .rounded(cx.theme().radius)
        .bg(cx.theme().muted.opacity(0.5))
}
