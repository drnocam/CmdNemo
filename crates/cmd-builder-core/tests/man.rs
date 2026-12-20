use std::collections::BTreeSet;

use cmd_builder_core::{CommandSpec, ManPage, Opt, Place, Rule, Text, Warning, builtin_specs};

const MAN: &str = "\
LS(1)                  User Commands                  LS(1)

NAME
       ls - list directory contents

SYNOPSIS
       ls [OPTION]... [FILE]...

DESCRIPTION
       List information about the FILEs.

       -a, --all
              do not ignore entries starting with .

              -x inside a second paragraph

       --color[=WHEN]
              color the output WHEN

   Sorting
       -I, --ignore=PATTERN
              do not list implied entries
              matching shell PATTERN

       -p     append / indicator

       -w num Set the output width

SEE ALSO
       -z, --zzz
              not an option
";

const HELP: &str = "\
Usage: demo [OPTION]... SOURCE [DEST]
Copies things.

Options:
  -v, --verbose              explain what is being done
      --backup <dir>         keep a backup in dir
                             -q is mentioned here
  -o FILE, --output=FILE     write to FILE
";

#[test]
fn man_page_options_are_read() {
    let page = ManPage::parse(MAN);
    assert_eq!(page.summary, "list directory contents");
    assert_eq!(page.operands, ["file"]);
    let rows: Vec<_> = page
        .options
        .iter()
        .map(|o| {
            (
                o.flags(),
                o.arg.as_str(),
                o.help.as_str(),
                o.section.as_str(),
            )
        })
        .collect();
    assert_eq!(
        rows,
        [
            (
                "-a --all".into(),
                "",
                "do not ignore entries starting with .",
                "DESCRIPTION"
            ),
            ("--color".into(), "", "color the output WHEN", "DESCRIPTION"),
            (
                "-I --ignore".into(),
                "={{pattern}}",
                "do not list implied entries matching shell PATTERN",
                "Sorting"
            ),
            ("-p".into(), "", "append / indicator", "Sorting"),
            ("-w".into(), "{{num}}", "Set the output width", "Sorting"),
        ]
    );
}

#[test]
fn help_output_is_read() {
    let page = ManPage::parse(HELP);
    assert_eq!(page.operands, ["source", "dest"]);
    let rows: Vec<_> = page
        .options
        .iter()
        .map(|o| (o.flags(), o.arg.as_str(), o.help.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("-v --verbose".into(), "", "explain what is being done"),
            (
                "--backup".into(),
                "{{dir}}",
                "keep a backup in dir -q is mentioned here"
            ),
            ("-o --output".into(), "={{file}}", "write to FILE"),
        ]
    );
}

#[test]
fn bold_text_is_cleaned() {
    let page = ManPage::parse(
        "OPTIONS\n       -\u{8}-a\u{8}a, \u{1b}[1m--all\u{1b}[0m\n              x\n",
    );
    assert_eq!(page.options[0].flags(), "-a --all");
}

#[test]
fn new_definition_from_man_is_valid_and_builds() {
    let page = ManPage::parse(MAN);
    let mut spec = CommandSpec {
        id: "ls".into(),
        program: "ls".into(),
        ..CommandSpec::default()
    };
    let all: BTreeSet<usize> = (0..page.options.len()).collect();
    spec.merge_man(&page, &all);
    let spec = CommandSpec::parse(&spec.to_json()).unwrap();
    assert_eq!(spec.groups.len(), 3);
    let mut state = spec.default_state();
    for id in ["all", "p", "ignore", "file"] {
        spec.toggle(&mut state, id);
    }
    assert_eq!(spec.build(&state), "ls -ap --ignore={{pattern}} {{file}}");
}

#[test]
fn update_keeps_existing_options() {
    let mut tar = builtin_specs().remove(0);
    let before = tar.clone();
    let page = ManPage::parse(
        "OPTIONS\n       -c, --create\n              other text\n\n       --totals\n              print totals\n",
    );
    assert_eq!(tar.man_new(&page), [1]);
    assert!(tar.man_gone(&page).contains(&"-x --extract".to_string()));
    tar.merge_man(&page, &BTreeSet::from([1]));
    assert_eq!(tar.options[..before.options.len()], before.options[..]);
    assert_eq!(tar.options.len(), before.options.len() + 1);
    assert!(tar.man_new(&page).is_empty());
    CommandSpec::parse(&tar.to_json()).unwrap();
}

#[test]
fn removing_an_option_removes_its_references() {
    let mut spec = builtin_specs().remove(0);
    for id in ["extract", "file", "target"] {
        spec.remove_option(id);
    }
    CommandSpec::parse(&spec.to_json()).unwrap();
    spec.remove_group("op");
    CommandSpec::parse(&spec.to_json()).unwrap();
    assert!(spec.option("create").is_none());

    let mut spec = CommandSpec {
        rules: vec![Rule::default()],
        warnings: vec![
            Warning {
                when: vec!["a".into()],
                ..Warning::default()
            },
            Warning::default(),
        ],
        ..CommandSpec::default()
    };
    spec.remove_option("a");
    // Henüz doldurulmamış kural ve koşulsuz uyarı kalır.
    assert_eq!((spec.rules.len(), spec.warnings.len()), (1, 1));
}

#[test]
fn option_ids_are_unique() {
    let mut spec = CommandSpec::default();
    let option = Opt {
        long: "--sudo".into(),
        place: Place::Middle,
        ..Opt::default()
    };
    spec.add_option(option.clone());
    spec.add_option(option);
    assert_eq!(spec.options[0].id, "sudo-2");
    assert_eq!(spec.options[1].id, "sudo-3");
}

#[test]
fn text_is_set_per_language() {
    let langs = ["en", "tr"];
    let mut text = Text::default();
    text.set("tr", "Ses", &langs);
    assert_eq!((text.exact("en"), text.get("en")), ("", "Ses"));
    text.set("tr", "", &langs);
    assert_eq!(text, Text::default());

    let mut text = Text::Same("gzip".into());
    text.set("tr", "gzip sıkıştırma", &langs);
    assert_eq!(text.exact("en"), "gzip");
}
