use crate::mount::{Fixture, bounded, orig};
use hanlin::board::Draft;
use hanlin::error::Class;
use hanlin::model::Origin;
use hanlin::mount::{MAXROWS, Request, VERSION};
use hanlin::store::Store;
use serde_json::{Value, json};
use std::fs;
use tempfile::tempdir;

fn deny(fix: &Fixture, req: Request, class: Class) {
    let err = Store::query(fix.dir.path(), |s| s.mount(&req)).expect_err("mount err");
    assert_eq!(err.class, class, "{err}");
}

fn collect(fix: &Fixture, origin: &Origin, page: &str) -> (usize, Vec<String>) {
    let mut cursor = None;
    let mut lines = Vec::new();
    let mut pages = 0usize;
    loop {
        let resp = fix.query(origin.clone(), page, cursor);
        bounded(&resp);
        pages += 1;
        lines.extend(
            resp.rows
                .into_iter()
                .filter(|r| r.id.starts_with("line:"))
                .map(|r| r.text),
        );
        if resp.next.is_none() {
            return (pages, lines);
        }
        cursor = resp.next;
    }
}

#[test]
fn paginationandlongbody() {
    let fix = Fixture::new();
    let src = orig("codex", "lab", "P");
    let huge = "汉abc1234".repeat(10_000);
    let quoted = "\"".repeat(40_000);
    let multi = (1..=75)
        .map(|n| format!("line-{n}"))
        .collect::<Vec<_>>()
        .join("\n");
    Store::mutate(fix.dir.path(), |s| {
        for idx in 0..35 {
            s.establish(
                &format!("f-{idx:02}"),
                "batch",
                vec![("author".to_owned(), "author".to_owned())],
                Some(src.clone()),
            )?;
        }
        for (key, body) in [
            ("huge", "legacy".to_owned()),
            ("multi", multi),
            ("quoted", "legacy".to_owned()),
        ] {
            s.publish(Draft {
                formation: "f-00".to_owned(),
                author: "coordinator".to_owned(),
                binding: None,
                key: key.to_owned(),
                body,
                mentions: Vec::new(),
                reply: false,
            })?;
        }
        Ok(())
    })
    .expect("setup");
    let path = fix.dir.path().join("ledger.json");
    let mut ledger: Value =
        serde_json::from_slice(&fs::read(&path).expect("read ledger")).expect("decode ledger");
    for (key, body) in [("huge", &huge), ("quoted", &quoted)] {
        let post = ledger["posts"]
            .as_array_mut()
            .expect("posts")
            .iter_mut()
            .find(|post| post["formation"] == "f-00" && post["key"] == key)
            .expect("legacy post");
        post["body"] = json!(body);
    }
    fs::write(&path, serde_json::to_vec(&ledger).expect("encode ledger"))
        .expect("write legacy ledger");
    let before = fs::read(&path).expect("before");

    let p1 = fix.query(src.clone(), "root", None);
    bounded(&p1);
    assert_eq!(p1.rows.len(), MAXROWS);
    let p2 = fix.query(src.clone(), "root", p1.next.clone());
    bounded(&p2);
    assert_eq!(p2.rows.len(), 3);
    assert!(p2.next.is_none());

    let f00 = fix.query(src.clone(), p1.rows[0].page.as_deref().expect("f00"), None);
    for (postid, expected) in [("post:1", huge), ("post:3", quoted)] {
        let ppage = f00
            .rows
            .iter()
            .find(|r| r.id == postid)
            .and_then(|r| r.page.clone())
            .expect(postid);
        let (pages, chunks) = collect(&fix, &src, &ppage);
        assert!(pages >= 2);
        assert_eq!(chunks.concat(), expected);
    }

    let continued = f00
        .rows
        .iter()
        .find(|r| r.id == "post:2")
        .and_then(|r| r.page.clone())
        .expect("post 2");
    let (_, lines) = collect(&fix, &src, &continued);
    assert_eq!(lines.len(), 75);
    assert_eq!(lines[0], "line-1");
    assert_eq!(lines[74], "line-75");
    assert_eq!(fs::read(&path).expect("after"), before);
}

#[test]
fn isolationanderrors() {
    let fix = Fixture::new();
    let a = orig("codex", "ns-a", "A");
    let b = orig("codex", "ns-b", "A");
    let otherrt = orig("agy", "ns-a", "A");
    let empty = orig("codex", "ns-empty", "A");
    Store::mutate(fix.dir.path(), |s| {
        for idx in 0..33 {
            s.establish(
                &format!("a-{idx:02}"),
                "from a",
                vec![("author".to_owned(), "author".to_owned())],
                Some(a.clone()),
            )?;
        }
        s.establish(
            "b-00",
            "from b",
            vec![("author".to_owned(), "author".to_owned())],
            Some(b.clone()),
        )?;
        Ok(())
    })
    .expect("setup");

    let ra = fix.query(a.clone(), "root", None);
    let rb = fix.query(b.clone(), "root", None);
    let rempty = fix.query(empty, "root", None);
    assert_eq!(rb.rows.len(), 1);
    assert_eq!(rb.rows[0].id, "formation:b-00");
    assert!(fix.query(otherrt, "root", None).rows.is_empty());
    assert_eq!(rempty.summary, "0 个编组");
    assert!(rempty.rows.is_empty() && rempty.next.is_none());

    let apage = ra.rows[0].page.clone().expect("a page");
    let acursor = ra.next.clone().expect("a cursor");
    let bpage = rb.rows[0].page.clone().expect("b page");
    deny(
        &fix,
        Request {
            version: VERSION,
            origin: b.clone(),
            page: apage.clone(),
            cursor: None,
        },
        Class::Policy,
    );
    deny(
        &fix,
        Request {
            version: VERSION,
            origin: b.clone(),
            page: "root".to_owned(),
            cursor: Some(acursor.clone()),
        },
        Class::Policy,
    );
    let ahash = apage.split(':').nth(3).expect("hash");
    deny(
        &fix,
        Request {
            version: VERSION,
            origin: a,
            page: apage.clone(),
            cursor: Some(acursor),
        },
        Class::Input,
    );
    let btag = bpage.split(':').nth(1).expect("tag");
    deny(
        &fix,
        Request {
            version: VERSION,
            origin: b.clone(),
            page: format!("v1:{btag}:f:{ahash}"),
            cursor: None,
        },
        Class::Missing,
    );
    for (ver, page, cursor) in [
        (2, "root", None),
        (VERSION, "b-00", None),
        (VERSION, "root", Some(String::new())),
    ] {
        deny(
            &fix,
            Request {
                version: ver,
                origin: b.clone(),
                page: page.to_owned(),
                cursor,
            },
            Class::Input,
        );
    }
}

#[test]
fn sanitizationandlegacy() {
    let dir = tempdir().expect("tempdir");
    let legacy = r#"{"version":1,"revision":3,"counter":5,"templates":{},"formations":{"old":{"id":"old","goal":"legacy untagged","status":"open","sequence":1,"seats":{}}},"posts":[{"id":5,"formation":"old","sequence":1,"author":"author","binding":null,"key":"k1","body":"secret legacy","mentions":[]}],"cursors":{},"obligations":{},"observations":[]}"#;
    fs::write(dir.path().join("ledger.json"), legacy).expect("write");
    let src = orig("codex", "lab", "S");
    let empty = Store::query(dir.path(), |s| {
        s.mount(&Request {
            version: VERSION,
            origin: src.clone(),
            page: "root".to_owned(),
            cursor: None,
        })
    })
    .expect("legacy root");
    assert_eq!(empty.summary, "0 个编组");
    assert!(empty.rows.is_empty());

    Store::mutate(dir.path(), |s| {
        s.establish(
            "safe",
            "\x1b[31mred\x1b[0m\u{202E}goal\tline\nnext",
            vec![("author".to_owned(), "author".to_owned())],
            Some(src.clone()),
        )?;
        s.publish(Draft {
            formation: "safe".to_owned(),
            author: "coordinator".to_owned(),
            binding: None,
            key: "esc".to_owned(),
            body: "\x1b]8;;https://evil.test\x07click\x1b]8;;\x07 \x1b]52;c;ZGF0YQ==\x07\x1bP1$r\x1b\\\u{009B}2J\x00ok\x7f"
                .to_owned(),
            mentions: Vec::new(),
            reply: false,
        })?;
        Ok(())
    })
    .expect("safe");

    let root = Store::query(dir.path(), |s| {
        s.mount(&Request {
            version: VERSION,
            origin: src.clone(),
            page: "root".to_owned(),
            cursor: None,
        })
    })
    .expect("root");
    assert_eq!(root.rows.len(), 1);
    let detail = Store::query(dir.path(), |s| {
        s.mount(&Request {
            version: VERSION,
            origin: src.clone(),
            page: root.rows[0].page.clone().expect("safe page"),
            cursor: None,
        })
    })
    .expect("detail");
    let permalink = detail
        .rows
        .iter()
        .find(|r| r.id == "post:1")
        .and_then(|r| r.page.clone())
        .expect("post");
    let post = Store::query(dir.path(), |s| {
        s.mount(&Request {
            version: VERSION,
            origin: src,
            page: permalink,
            cursor: None,
        })
    })
    .expect("post view");
    for text in detail
        .rows
        .iter()
        .chain(post.rows.iter())
        .map(|r| r.text.as_str())
    {
        assert!(!text.contains('\x1b'));
        assert!(!text.contains("evil.test"));
        assert!(!text.chars().any(|c| c.is_control() || c == '\u{202E}'));
    }
    assert!(detail.rows.iter().any(|r| r.text.contains("redgoal")));
    assert!(
        post.rows
            .iter()
            .any(|r| r.text.contains("click") && r.text.contains("ok"))
    );
}
