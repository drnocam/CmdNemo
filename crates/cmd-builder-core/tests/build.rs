use cmd_builder_core::*;

fn spec(id: &str) -> CommandSpec {
    builtin_specs().into_iter().find(|s| s.id == id).unwrap()
}

#[test]
fn tar_default() {
    let tar = spec("tar");
    assert_eq!(
        tar.build(&tar.default_state()),
        "tar -czvf {{file}} {{hedef}}"
    );
    assert_eq!(
        tar.suggest_name(&tar.default_state(), "tr"),
        "Arşiv oluştur · gzip"
    );
}

#[test]
fn tar_templates() {
    let tar = spec("tar");
    let built: Vec<String> = tar
        .templates
        .iter()
        .map(|t| tar.build(&tar.template_state(t)))
        .collect();
    assert_eq!(
        built,
        [
            "tar -cvf yedek.tar klasor/",
            "tar -czvf yedek.tar.gz klasor/",
            "tar -xzvf yedek.tar.gz",
            "tar -xzvf yedek.tar.gz -C /hedef/dizin",
            "tar -tvf yedek.tar.gz",
            "tar -czvf yedek.tar.gz --exclude='*.log' proje/",
            "tar -xzvf yedek.tar.gz yol/dosya.txt",
        ]
    );
}

#[test]
fn tar_rules() {
    let tar = spec("tar");
    let mut state = tar.default_state();
    assert!(matches!(
        tar.availability(&state, "target"),
        Availability::Required(_)
    ));
    assert!(matches!(
        tar.availability(&state, "keep"),
        Availability::Disabled(_)
    ));
    tar.toggle(&mut state, "exclude");
    tar.toggle(&mut state, "extract");
    assert_eq!(tar.availability(&state, "target"), Availability::Open);
    assert!(matches!(
        tar.availability(&state, "exclude"),
        Availability::Disabled(_)
    ));
    assert_eq!(tar.build(&state), "tar -xzvf {{file}} {{hedef}}");
    tar.toggle(&mut state, "target");
    assert_eq!(tar.build(&state), "tar -xzvf {{file}}");

    let mut state = tar.default_state();
    tar.toggle(&mut state, "append");
    for id in ["gzip", "bzip2", "xz"] {
        assert!(matches!(
            tar.availability(&state, id),
            Availability::Disabled(_)
        ));
    }
    assert_eq!(tar.build(&state), "tar -rvf {{file}} {{hedef}}");
    // Kural kalkınca önceki sıkıştırma geri gelir.
    tar.toggle(&mut state, "create");
    assert_eq!(tar.build(&state), "tar -czvf {{file}} {{hedef}}");
}

#[test]
fn file_and_sudo() {
    let tar = spec("tar");
    let mut state = tar.default_state();
    let before = tar.warnings(&state).len();
    tar.toggle(&mut state, "file");
    assert_eq!(tar.build(&state), "tar -czv {{hedef}}");
    assert_eq!(tar.warnings(&state).len(), before + 1);
    state.sudo = true;
    assert!(tar.build(&state).starts_with("sudo tar "));
    // Zorunlu tek seçim kaldırılamaz.
    tar.toggle(&mut state, "create");
    assert!(tar.missing(&state).is_empty());
}

#[test]
fn echo_values_and_missing() {
    let echo = spec("echo");
    let built: Vec<String> = echo
        .templates
        .iter()
        .map(|t| echo.build(&echo.template_state(t)))
        .collect();
    assert_eq!(
        built,
        [
            "echo \"Merhaba dünya\"",
            "echo \"$PATH\"",
            "echo -e \"bir\\niki\""
        ]
    );
    assert_eq!(echo.missing(&State::default()).len(), 1);
}

#[test]
fn redirects() {
    let echo = spec("echo");
    let mut state = echo.default_state();
    state.redirect = Redirect::silent();
    assert_eq!(echo.build(&state), "echo \"{{metin}}\" >/dev/null 2>&1");
    let both = Redirect {
        stdout: Stdout::File("a.log".into()),
        stderr: Stderr::WithStdout,
    };
    assert_eq!(both.suffix(false), " > a.log 2>&1");
    assert_eq!(both.suffix(true), " 2>&1");
}

#[test]
fn chains() {
    let specs = builtin_specs();
    let mut chain = Chain {
        input: None,
        nodes: vec![
            Node::param(&specs[0]),
            Node::plain("sort"),
            Node::plain("wc -l"),
        ],
        ..Default::default()
    };
    if let Body::Param { state, .. } = &mut chain.nodes[0].body {
        state.redirect = Redirect::silent(); // zincirde yok sayılır
    }
    chain.nodes[0].redirect.stderr = Stderr::Null;
    chain.output.stdout = Stdout::Append("{{dosya}}".into());
    assert_eq!(
        chain.build(&specs),
        "tar -czvf {{file}} {{hedef}} 2>/dev/null | sort | wc -l >> {{dosya}}"
    );
    chain.nodes[0].link = Link::And;
    assert_eq!(chain.warnings(&specs), [ChainWarning::PipeTakesLast(1)]);
    chain.nodes = vec![Node::plain("sudo echo a"), Node::plain("")];
    chain.nodes[0].link = Link::Then;
    chain.output.stdout = Stdout::File("/etc/x".into());
    assert_eq!(chain.build(&specs), "sudo echo a > /etc/x");
    assert_eq!(
        chain.warnings(&specs),
        [ChainWarning::Empty(1), ChainWarning::SudoRedirect]
    );
    chain.output_sudo = true;
    assert_eq!(
        chain.build(&specs),
        "sudo echo a | sudo tee /etc/x >/dev/null"
    );
    assert_eq!(chain.warnings(&specs), [ChainWarning::Empty(1)]);
}

#[test]
fn output_covers_the_whole_chain() {
    let mut chain = Chain {
        nodes: vec![Node::plain("a"), Node::plain("b")],
        ..Default::default()
    };
    chain.output.stdout = Stdout::File("f".into());
    assert_eq!(chain.build(&[]), "a | b > f");
    chain.output.stderr = Stderr::WithStdout;
    assert_eq!(chain.build(&[]), "{ a | b; } > f 2>&1");
    chain.nodes[0].link = Link::And;
    chain.output.stderr = Stderr::Screen;
    assert_eq!(chain.build(&[]), "{ a && b; } > f");
    chain.output_sudo = true;
    chain.output.stdout = Stdout::Append("f".into());
    chain.output.stderr = Stderr::WithStdout;
    assert_eq!(
        chain.build(&[]),
        "{ a && b; } 2>&1 | sudo tee -a f >/dev/null"
    );
}

#[test]
fn old_node_redirects_move_to_the_output_without_changing_the_command() {
    let mut chain = Chain {
        nodes: vec![Node::plain("a"), Node::plain("b")],
        ..Default::default()
    };
    chain.nodes[0].redirect.stderr = Stderr::WithStdout;
    chain.nodes[1].redirect.stdout = Stdout::File("f".into());
    let before = chain.build(&[]);
    assert_eq!(before, "a 2>&1 | b > f");
    chain.normalize();
    assert_eq!(chain.build(&[]), before);
    assert_eq!(chain.output.stdout, Stdout::File("f".into()));
    // `a && b > f` yalnız b'yi yazar: taşınsaydı anlamı değişirdi.
    let mut chain = Chain {
        nodes: vec![Node::plain("a"), Node::plain("b")],
        ..Default::default()
    };
    chain.nodes[0].link = Link::And;
    chain.nodes[1].redirect.stdout = Stdout::File("f".into());
    chain.normalize();
    assert_eq!(chain.build(&[]), "a && b > f");
}

#[test]
fn compound_is_grouped_only_when_redirected() {
    let one = |command: &str, redirect| {
        Chain {
            nodes: vec![Node::plain(command)],
            output: redirect,
            ..Default::default()
        }
        .build(&[])
    };
    assert_eq!(one("a | b", Redirect::default()), "a | b");
    assert_eq!(
        one("a | b", Redirect::silent()),
        "{ a | b; } >/dev/null 2>&1"
    );
    assert_eq!(
        one("awk 'a|b' 2>&1", Redirect::silent()),
        "awk 'a|b' 2>&1 >/dev/null 2>&1"
    );
}

#[test]
fn source_round_trip_and_bad_specs() {
    let tar = spec("tar");
    let source = Source::Param {
        spec: "tar".into(),
        state: tar.template_state(&tar.templates[5]),
    };
    assert_eq!(Source::from_json(&source.to_json()), source);
    assert_eq!(Source::from_json("bozuk"), Source::Plain);
    assert_eq!(CommandSpec::parse(&tar.to_json()).unwrap(), tar);
    let bad = r#"{"id":"x","program":"x","defaults":["yok"]}"#;
    assert!(CommandSpec::parse(bad).unwrap_err().contains("yok"));
}
