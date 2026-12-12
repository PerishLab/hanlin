use super::{Env, denied};

#[test]
fn limits() {
    let env = Env::new();
    env.formation("wave");
    env.template();
    let binding = env.bind("alpha", "first");
    let body = format!("{}a", "界".repeat(341));
    let over = format!("{body}a");
    let post = [
        "post",
        "--formation",
        "wave",
        "--author",
        "coordinator",
        "--key",
        "boundary",
    ];
    let posting = |text| [post.as_slice(), &["--body", text]].concat();
    assert_eq!(env.run(&posting(&body))["body"], body);
    env.deny(&posting(&over), "1025 UTF-8 bytes (limit 1024)");
    let reply = [
        posting(&over).as_slice(),
        &["--mention", "alpha", "--reply"],
    ]
    .concat();
    env.deny(&reply, "[[material:notes@1]]");
    assert!(!env.home.join("logs").exists());

    let assign = [
        "obligation",
        "assign",
        "--formation",
        "wave",
        "--seat",
        "alpha",
        "--duty",
        "implement",
        "--summary",
    ];
    env.deny(&[assign.as_slice(), &[&over]].concat(), "1025 UTF-8 bytes");
    env.deny(
        &[assign.as_slice(), &["short", "--artifact", &over]].concat(),
        "1025 UTF-8 bytes",
    );
    let id = env.run(&[assign.as_slice(), &[&body]].concat())["id"].to_string();
    for (command, flag) in [
        ("submit", "--artifact"),
        ("block", "--reason"),
        ("judge", "--detail"),
    ] {
        let mut args = vec![
            "obligation",
            command,
            "--obligation",
            &id,
            "--binding",
            &binding,
            flag,
            &over,
        ];
        if command == "judge" {
            args.extend(["--approved", "false", "--repair", "alpha"]);
        }
        env.deny(&args, "1025 UTF-8 bytes");
        args[7] = "[[material:unknown]]";
        env.deny(&args, "not found in formation");
    }
    let unused = Env::new();
    let commission = [
        "commission",
        "--caller",
        "none",
        "--no-origin",
        "--no-serve",
        "--formation",
        "new",
        "--goal",
        "ship",
        "--cwd",
        ".",
        "--template",
        "solo",
        "--tier",
        "standard",
        "--summary",
    ];
    for (summary, expected) in [
        (&*over, "1025 UTF-8 bytes"),
        ("[[material:unknown]]", "not found in formation"),
    ] {
        let args = [commission.as_slice(), &[summary]].concat();
        denied(
            unused.command(&args).output().expect("commission"),
            expected,
        );
        assert!(!unused.home.exists());
    }
}

#[test]
fn references() {
    let env = Env::new();
    env.formation("wave");
    env.formation("other");
    env.run(&[
        "material",
        "create",
        "--formation",
        "other",
        "--name",
        "foreign",
        "--author",
        "coordinator",
        "--body",
        "outside",
    ]);
    env.run(&[
        "material",
        "create",
        "--formation",
        "wave",
        "--name",
        "design",
        "--author",
        "coordinator",
        "--body",
        "inside",
    ]);
    let post = [
        "post",
        "--formation",
        "wave",
        "--author",
        "coordinator",
        "--key",
        "notes",
        "--body",
    ];
    env.run(&[
        "material",
        "create",
        "--formation",
        "wave",
        "--name",
        "约定",
        "--author",
        "coordinator",
        "--body",
        "可引用",
    ]);
    let text =
        "Plain design@9, #1, [[material:design]], [[material:design@1]] and [[material:约定]]";
    assert_eq!(env.run(&[post.as_slice(), &[text]].concat())["body"], text);
    for (reference, expected) in [
        ("[[material:design@9]]", "not found in formation"),
        ("[[material:foreign]]", "not found in formation"),
        (
            "[[material:other/design]]",
            "references stay in one formation",
        ),
        ("[[material:design@0]]", "positive integer"),
        ("[[material:design", "unclosed material reference"),
    ] {
        env.deny(
            &[
                post.as_slice(),
                &[reference, "--mention", "alpha", "--reply"],
            ]
            .concat(),
            expected,
        );
    }
    let fresh = [
        "post",
        "--formation",
        "wave",
        "--author",
        "coordinator",
        "--key",
        "new",
        "--body",
        "[[material:missing]]",
        "--mention",
        "beta",
        "--reply",
    ];
    env.deny(&fresh, "not found in formation");
    assert!(!env.home.join("logs").exists());
    assert_eq!(
        env.run(&["read", "--formation", "wave", "--sequence", "#1"])["body"],
        text
    );

    env.template();
    let args = [
        "commission",
        "--caller",
        "none",
        "--no-origin",
        "--no-serve",
        "--formation",
        "wave",
        "--goal",
        "ship",
        "--cwd",
        ".",
        "--template",
        "solo",
        "--tier",
        "standard",
        "--seat",
        "beta",
        "--summary",
    ];
    env.deny(
        &[args.as_slice(), &["[[material:foreign]]"]].concat(),
        "not found in formation",
    );
    assert!(!env.home.join("logs").exists());
    env.run(&[args.as_slice(), &["[[material:design@1]]"]].concat());
}

#[test]
fn observer() {
    let env = Env::new();
    env.formation("wave");
    let write = [
        "material",
        "create",
        "--formation",
        "wave",
        "--name",
        "design",
        "--author",
        "coordinator",
        "--body",
        "inside",
    ];
    env.deny(
        &[
            "material",
            "create",
            "--formation",
            "wave",
            "--name",
            "design",
            "--author",
            "observer",
            "--body",
            "inside",
        ],
        "reserved for close reviews",
    );
    let before = env.ledger();
    let observer = |args: &[&str]| {
        env.command(args)
            .env("HANLIN_OBSERVER", "3")
            .output()
            .expect("observer CLI")
    };
    denied(observer(&write), "observer may only read");
    denied(
        env.command(&write)
            .env("HANLIN_DEPTH", "1")
            .output()
            .expect("worker CLI"),
        "seat material writes require a binding",
    );
    assert_eq!(env.ledger(), before);
    env.run(&write);
    assert_eq!(
        super::value(observer(&[
            "material",
            "read",
            "--formation",
            "wave",
            "--reference",
            "design"
        ]))["body"],
        "inside"
    );
}
