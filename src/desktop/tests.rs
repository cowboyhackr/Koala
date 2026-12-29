use super::{Cancel, Event, document, engine, json, store::*};
#[cfg(feature = "snapshots")]
use super::{Cmd::*, Desktop, Modal, Tab, TestAppContext};
use std::fs;
#[cfg(feature = "snapshots")]
#[gpui::test]
fn private_preview_waits_for_the_committed_source_and_skips_empty_runs(
    cx: &mut gpui::TestAppContext,
) {
    let w = cx.add_window(Desktop::new);
    w.update(cx, |app, _, _| {
        let (mut data, builder) = crate::tree_preview::sample();
        data.paused_until = 0;
        let source = data.agents[0].id.clone();
        data.new_chat(String::new(), source.clone());
        let key = data.current.clone();
        app.data = data;
        for add in [false, true] {
            app.jobs.insert(
                key.clone(),
                crate::Pending {
                    snapshot: None,
                    progress: Default::default(),
                    first_event: 0,
                    connections: vec![],
                    mail_start: None,
                    mail_threads: false,
                    delivery: String::new(),
                    assess_tree: false,
                    paused: Default::default(),
                    stop: Default::default(),
                    stop_cause: Default::default(),
                    start: std::time::Instant::now(),
                    started_at: 1700000002,
                    using_tools: false,
                    output: String::new(),
                    reasoning: String::new(),
                },
            );
            app.receive(&key, Event::Request(json!({"model":"test"})));
            if add {
                let person = app.data.ext.families[&source].people["p2"].clone();
                let saved = json!({
                    "action": {"tool":"family"},
                    "result": {"kind":"person", "entry":person, "id":"new"}
                });
                app.receive(&key, Event::Tool(saved, None));
                assert_eq!(app.data.ext.queue, [builder.agent.clone()]);
                assert_eq!(app.pending_preview(), None);
            }
            app.receive(&key, Event::Response("Done".into(), String::new()));
            app.receive(&key, Event::End(Ok(())));
            assert_eq!(app.pending_preview(), add.then(|| builder.agent.clone()));
        }
    })
    .unwrap();
}
#[test]
fn private_workspace_persists_without_cross_project_context() {
    let root = std::env::temp_dir().join(id());
    let (p, mut s) = Profile::open(root.clone()).unwrap();
    assert!(Profile::open(root.clone()).is_err());
    for name in ["first", "second"] {
        s.projects.push(Project {
            id: name.into(),
            name: name.into(),
            context: format!("{name} context"),
            memory: format!("{name} memory"),
            ..Default::default()
        });
    }
    s.new_chat("first".into(), String::new());
    s.chats[0].draft = "unfinished".into();
    let body = s.request(&s.chats[0]).unwrap().to_string();
    assert!(
        body.contains("first memory") && body.contains("first context") && !body.contains("second")
    );
    let mut missing = s.chats[0].clone();
    missing.project = "missing".into();
    assert!(s.request(&missing).is_err());
    p.save(&s).unwrap();
    drop(p);
    let (p, s) = Profile::open(root.clone()).unwrap();
    assert_eq!(s.chat().unwrap().draft, "unfinished");
    drop(p);
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn invalid_profile_is_not_replaced() {
    let root = std::env::temp_dir().join(id());
    fs::create_dir(&root).unwrap();
    fs::write(root.join("workspace.json"), b"{").unwrap();
    assert!(Profile::open(root.clone()).is_err());
    assert_eq!(fs::read(root.join("workspace.json")).unwrap(), b"{");
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn yaml_excludes_identity_and_checkpoint_and_schedule_survives() {
    let t = time::OffsetDateTime::now_utc();
    let a = Agent {
        name: "test".into(),
        instructions: "check".into(),
        scheduled: true,
        repeat: "Every minute".into(),
        ..Default::default()
    };
    let start = t.unix_timestamp();
    let yaml = serde_yaml_ng::to_string(&a).unwrap();
    assert!(!yaml.contains(&a.id));
    assert!(serde_yaml_ng::from_str::<Agent>(&format!("{yaml}\nid: replacement")).is_err());
    let mut record: AgentRecord = a.clone().into();
    record.started(start, true);
    let restored: AgentRecord =
        serde_json::from_str(&serde_json::to_string(&record).unwrap()).unwrap();
    assert_eq!(restored.id, a.id);
    assert!(!restored.due(start));
    assert!(restored.due(start + 60));
    assert!(
        Agent {
            time: "25:12".into(),
            ..a
        }
        .validate(&Store::default())
        .is_err()
    );
}
#[test]
fn folder_scope_and_tool_allowlist() {
    let root = std::env::temp_dir().join(id());
    fs::create_dir(&root).unwrap();
    let inside = root.join("allowed");
    fs::create_dir(&inside).unwrap();
    fs::write(root.join("outside"), b"outside").unwrap();
    fs::write(inside.join("inside"), b"inside").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("outside"), inside.join("escape")).unwrap();
    let conn = Connection {
        id: "c".into(),
        folder: inside.to_string_lossy().into(),
        ..Default::default()
    };
    let a = json!({"tool":"read_file","connection":"c","path":"inside"});
    let mut s = Scope::default();
    assert!(engine::tool(&s, std::slice::from_ref(&conn), &a, "p").is_err());
    s.tools.push("read_file".into());
    assert!(engine::tool(&s, std::slice::from_ref(&conn), &a, "p").is_err());
    s.connections.push("c".into());
    assert_eq!(
        engine::tool(&s, std::slice::from_ref(&conn), &a, "p")
            .unwrap()
            .0["text"],
        "inside"
    );
    for path in ["../outside", "escape", "/etc/hosts"] {
        assert!(engine::read(&conn.folder, path).is_err());
    }
    s.tools.push("save_page".into());
    let (_, p) = engine::tool(
        &s,
        &[],
        &json!({"tool":"save_page","title":"Test","html":"<h1>Hello</h1>"}),
        "owner",
    )
    .unwrap();
    assert_eq!(p.unwrap().owner, "owner");
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn static_workspace_reader_never_loads_active_content() {
    let v = document::blocks(
        "<head><title>ignored</title></head><script>prompt('no')</script><h1>Title</h1><p>A &amp; B</p><img src='https://example.org/' alt='caption'>",
    );
    assert_eq!(
        v.iter().map(|v| v.1.as_str()).collect::<Vec<_>>(),
        ["Title", "A & B", "caption"]
    );
}
#[test]
fn endpoint_rejects_untrusted_hosts_and_invalid_paths() {
    for s in [
        "http://example.org",
        "http://localhost:80?token",
        "http://u:p@localhost",
        "http://localhost/files",
        "file:///foo",
    ] {
        assert!(engine::endpoint(s, true).is_err());
    }
    assert_eq!(
        engine::endpoint("http://localhost:8123/v1", true)
            .unwrap()
            .0,
        "http://127.0.0.1:8123/v1/chat/completions"
    );
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn form_yaml_round_trip_and_project_drafts(cx: &mut TestAppContext) {
    let window = cx.add_window(Desktop::new);
    window
        .update(cx, |app, _, cx| {
            app.dispatch(Open(Modal::Agent, String::new()), cx);
            app.put("name", "Native");
            assert_eq!(app.get("repairs"), "3");
            assert_eq!(app.get("retries"), "2");
            app.put("delay", "0.125");
            app.put("retries", "10");
            app.put("repairs", "20");
            app.put("unchanged", "20");
            app.put("sources", "Library | https://example.org/feed | /news/");
            app.put("tool/read_sources", "true");
            app.put("direct", "true");
            app.put("instructions", "Check");
            app.dispatch(TabYaml, cx);
            let yaml = app.get("yaml").replace("Native", "Renamed");
            app.put("yaml", yaml);
            app.dispatch(TabYaml, cx);
            assert_eq!(app.get("name"), "Renamed");
            assert_eq!(app.get("delay"), "0.125");
            assert_eq!(
                app.get("sources"),
                "Library | https://example.org/feed | /news/"
            );
            app.put("delay", "1.0001");
            app.dispatch(Save, cx);
            assert!(app.data.agents.is_empty());
            app.put("delay", "0.125");
            app.dispatch(Save, cx);
            assert_eq!(app.data.agents[0].settings.name, "Renamed");
            let key = app.data.agents[0].id.clone();
            app.dispatch(Open(Modal::Agent, key.clone()), cx);
            app.dispatch(TabYaml, cx);
            app.put("yaml", "invalid: value");
            app.dispatch(Save, cx);
            assert!(app.modal.is_some());
            assert_eq!(app.data.agents[0].id, key);
            app.dispatch(Close, cx);
            app.dispatch(Nav(Tab::Chats), cx);
            app.dispatch(Open(Modal::Project, String::new()), cx);
            app.put("name", "Test");
            app.dispatch(Save, cx);
            assert_eq!(app.data.project().unwrap().name, "Test");
            let first = app.data.current.clone();
            app.data.chats[0].draft = "Draft".into();
            app.dispatch(New(app.data.project.clone()), cx);
            assert!(app.get("prompt").is_empty());
            app.dispatch(Select(first), cx);
            assert_eq!(app.get("prompt"), "Draft");
        })
        .unwrap();
}
#[test]
fn streams_both_model_protocols_and_returns_empty_or_multipage_tool_results() {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    for compat in [true, false] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let server = format!(
            "http://{}{}",
            listener.local_addr().unwrap(),
            if compat { "/v1" } else { "" }
        );
        let root = std::env::temp_dir().join(id());
        fs::create_dir(&root).unwrap();
        if compat {
            for i in 0..205 {
                fs::write(root.join(format!("item-{i:03}.txt")), "Private contents").unwrap();
            }
        }
        let fixture = std::thread::spawn(move || {
            for step in 0..8 {
                let (mut stream, _) = listener.accept().unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(4)))
                    .unwrap();
                let mut reader = BufReader::new(&mut stream);
                let mut size = 0;
                loop {
                    let mut line = String::new();
                    assert!(reader.read_line(&mut line).unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(n) = line.to_lowercase().strip_prefix("content-length: ") {
                        size = n.trim().parse().unwrap();
                    }
                }
                let mut payload = vec![0; size];
                reader.read_exact(&mut payload).unwrap();
                let answer = if step == 0 {
                    json!({"models":[{"name":"test"}],"data":[{"id":"test"}]}).to_string()
                } else if step == 7 {
                    let req: serde_json::Value = serde_json::from_slice(&payload).unwrap();
                    assert_eq!(req["stream"], false);
                    assert_eq!(req["model"], "candidate");
                    assert!(req.get("tools").is_none());
                    assert_eq!(
                        req["messages"],
                        json!([{"role":"user","content":"Reference question"}])
                    );
                    if compat {
                        json!({"choices":[{"message":{"content":"Answer"},"finish_reason":"stop"}]})
                            .to_string()
                    } else {
                        json!({"message":{"content":"Answer"},"done":true}).to_string()
                    }
                } else {
                    let request: serde_json::Value = serde_json::from_slice(&payload).unwrap();
                    assert_eq!(request["model"], if step == 1 { "routine" } else { "test" });
                    let content = if step >= 4 {
                        assert_eq!(request["messages"].as_array().unwrap().len(), 1);
                        assert!(request.get("tools").is_none());
                        match step {
                            4 => json!({"item":"folders","count":12}),
                            5 => json!({"toolId":"read_file","input":{"path":"notes/agenda.txt"}}),
                            _ => json!({"toolId":"search","input":{"query":"wrong"}}),
                        }
                        .to_string()
                    } else if step == 1 {
                        json!({"tool":"open_page","url":"page-45"}).to_string()
                    } else if step == 2 {
                        let error =
                            request["messages"].as_array().unwrap().last().unwrap()["content"]
                                .as_str()
                                .unwrap();
                        assert!(error.contains("Choose a page reference from this request."));
                        json!({"tool":"list_files","connection":"c"}).to_string()
                    } else {
                        let result =
                            request["messages"].as_array().unwrap().last().unwrap()["content"]
                                .as_str()
                                .unwrap();
                        assert!(
                            !result.contains("directoryPages")
                                && !result.contains("Private contents")
                        );
                        if compat {
                            assert!(
                                result.contains("\"entryCount\":205")
                                    && result.contains("item-204.txt")
                            );
                        } else {
                            assert!(
                                result.contains("\"entries\":[]")
                                    && result.contains("\"entryCount\":0")
                            );
                        }
                        "Done".into()
                    };
                    if compat {
                        format!(
                            "data: {}\n\ndata: {}\n\ndata: [DONE]\n",
                            json!({"choices":[{"delta":{"content":content},"finish_reason":"stop"}]}),
                            json!({"choices":[],"usage":{"prompt_tokens":120,"completion_tokens":30,"prompt_tokens_details":{"cached_tokens":85}}})
                        )
                    } else {
                        format!("{}\n", json!({"message":{"content":content},"done":true}))
                    }
                };
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    answer.len(),
                    answer
                )
                .unwrap();
            }
        });
        let models = engine::models(&server, None, false).unwrap();
        assert_eq!(models, ["test"]);
        let (tx, rx) = async_channel::unbounded();
        let task = engine::Task {
            paused: Default::default(),
            server: server.clone(),
            body: json!({"model":"routine","stream_options":{"include_usage":compat},"messages":[{"role":"user","content":"test"}],"stream":true}),
            scope: Scope {
                grants: crate::Grants {
                    completion_model: Some("test".into()),
                    policy: crate::Policy {
                        repairs: 1,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                tools: vec!["list_files".into(), "open_page".into()],
                connections: vec!["c".into()],
                minutes: 1,
                steps: 2,
                ..Default::default()
            },
            connections: vec![Connection {
                id: "c".into(),
                folder: root.to_string_lossy().into(),
                ..Default::default()
            }],
            owner: "project".into(),
        };
        task.run(&tx, Cancel::default()).unwrap();
        let mut progress = vec![];
        let result = engine::benchmark(
            if compat { "vLLM" } else { "Ollama" },
            &server,
            "test",
            &Cancel::default(),
            |n| progress.push(n),
        )
        .unwrap();
        assert_eq!(progress, [1, 2, 3]);
        assert_eq!(result["toolsCorrect"], 1);
        assert_eq!(result["passed"], 2);
        assert_eq!(result["toolCount"], 2);
        assert_eq!(result["samples"][0]["passed"], true);
        assert_eq!(result["samples"][1]["passed"], true);
        assert_eq!(result["samples"][2]["passed"], false);
        assert_eq!(
            engine::evaluate(&server, "candidate", "Reference question").unwrap()["answer"],
            "Answer"
        );
        fixture.join().unwrap();
        drop(tx);
        let mut replies = vec![];
        let mut errors = vec![];
        let mut timings = 0;
        let mut pages = 0;
        let mut in_progress = None;
        while let Ok(v) = rx.try_recv() {
            if let Event::ToolStarted(ref name) = v {
                assert!(in_progress.replace(name.clone()).is_none());
                assert!(!replies.is_empty());
            }
            if let Event::Tool(ref receipt, _) = v {
                // The invalid page reference must fail during resolution,
                // before an operation can be shown as running.
                if receipt["action"]["tool"] == "open_page" {
                    assert!(in_progress.is_none());
                    assert!(receipt["error"].is_string());
                } else {
                    assert_eq!(in_progress.take().as_deref(), Some("list_files"));
                    assert_eq!(receipt["action"]["tool"], "list_files");
                }
            }
            if let Event::Decision(ref e) = v
                && let Some(u) = e.get("usage")
            {
                assert!(u["firstTokenMs"].is_number());
                let saved =
                    crate::stream_record::Pages::read("test", 0, &e["modelStream"]).unwrap();
                let events: serde_json::Value =
                    serde_json::from_str(&saved.page(0).unwrap()).unwrap();
                if compat {
                    assert!(events[0]["choices"][0]["delta"]["content"].is_string());
                    assert_eq!(events[1]["usage"]["completion_tokens"], 30);
                    assert_eq!(events.as_array().unwrap().len(), 2);
                } else {
                    assert_eq!(events[0]["done"], true);
                    assert!(events[0]["message"]["content"].is_string());
                    assert_eq!(events.as_array().unwrap().len(), 1);
                }
                if compat {
                    assert_eq!(u["fresh"], 35);
                    assert_eq!(u["cached"], 85);
                } else {
                    assert!(u["fresh"].is_null() && u["cached"].is_null());
                }
                timings += 1;
            }
            if let Event::Tool(ref e, _) = v
                && e["action"]["tool"] == "list_files"
            {
                let results = e["result"]["directoryPages"].as_array().unwrap();
                pages = results.len();
                assert_eq!(
                    results.last().unwrap()["next_offset"],
                    serde_json::Value::Null
                );
                if compat {
                    assert_eq!(results[1]["offset"], 100);
                    assert_eq!(results[1]["next_offset"], 200);
                }
            }
            if let Event::Tool(ref e, _) = v
                && e.get("error").is_some()
            {
                errors.push(e["action"].clone());
            }
            if let Event::Response(s, _) = v {
                replies.push(s)
            }
        }
        assert_eq!(errors, vec![json!({"tool":"open_page","url":"page-45"})]);
        assert_eq!(pages, if compat { 3 } else { 1 });
        assert_eq!(timings, 3);
        assert_eq!(replies.len(), 3);
        assert_eq!(replies[2], "Done");
        fs::remove_dir_all(root).unwrap();
    }
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn mouse_navigation_and_keyboard_input(cx: &mut TestAppContext) {
    use gpui::{Modifiers, point, px};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    cx.simulate_click(point(px(146.), px(109.)), Modifiers::default());
    cx.update(|_, cx| assert_eq!(app.read(cx).tab, Tab::Agents));
    cx.simulate_click(point(px(130.), px(152.)), Modifiers::default());
    cx.update(|_, cx| assert_eq!(app.read(cx).view, crate::View::Evals));
    cx.simulate_keystrokes("escape");
    cx.simulate_click(point(px(130.), px(198.)), Modifiers::default());
    cx.update(|_, cx| assert_eq!(app.read(cx).view, crate::View::Contexts));
    cx.simulate_keystrokes("escape");
    cx.simulate_click(point(px(130.), px(248.)), Modifiers::default());
    cx.update(|_, cx| assert_eq!(app.read(cx).modal, Some(Modal::Agent)));
    cx.simulate_input("test");
    cx.update(|_, cx| assert_eq!(app.read(cx).get("name"), "test"));
    cx.simulate_keystrokes("escape");
    cx.update(|_, cx| assert!(app.read(cx).modal.is_none()));
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn files_are_read_only_by_default_and_concurrent_edits_are_preserved(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(id());
    fs::create_dir(&root).unwrap();
    let file = root.join("notes.txt");
    fs::write(&file, "before").unwrap();
    let window = cx.add_window(Desktop::new);
    window
        .update(cx, |a, _, cx| {
            a.data.connections.push(Connection {
                id: "folder".into(),
                folder: root.to_string_lossy().into(),
                ..Default::default()
            });
            a.dispatch(Browse("folder".into(), String::new()), cx);
            a.dispatch(Edit("folder".into(), "notes.txt".into()), cx);
            assert_eq!(a.get("source"), "before");
            a.put("source", "edit");
            a.dispatch(Write, cx);
            assert!(!a.error.is_empty());
            assert_eq!(fs::read_to_string(&file).unwrap(), "before");
            a.data.connections[0].writable = true;
            fs::write(&file, "external").unwrap();
            a.dispatch(Write, cx);
            assert!(!a.error.is_empty());
            assert_eq!(fs::read_to_string(&file).unwrap(), "external");
            a.dispatch(Discard, cx);
            a.dispatch(Edit("folder".into(), "notes.txt".into()), cx);
            a.put("source", "updated");
            a.dispatch(Write, cx);
            assert_eq!(fs::read_to_string(&file).unwrap(), "updated");
        })
        .unwrap();
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn agent_follow_up_has_no_chat_project_or_unapproved_folders() {
    let mut s = Store {
        system: "private chat system prompt".into(),
        ..Default::default()
    };
    s.projects.push(Project {
        id: "p".into(),
        context: "private context".into(),
        ..Default::default()
    });
    let agent = Agent {
        name: "A".into(),
        instructions: "Check evidence".into(),
        tools: vec!["save_page".into()],
        ..Default::default()
    };
    let key = agent.id.clone();
    s.agents.push(agent.into());
    let chat = Chat {
        agent: key,
        project: "p".into(),
        messages: vec![Message::new("user", "Clarify.".into())],
        ..Default::default()
    };
    let req = s.request(&chat).unwrap().to_string();
    assert!(!req.contains("private context") && !req.contains("private chat system prompt"));
    assert!(
        req.contains("Clarify.")
            && req.contains("Check evidence")
            && req.contains("save_page")
            && !req.contains("read_file")
    );
}

#[test]
fn supported_research_is_provisional_and_only_shared_by_grant() {
    let mut s = Store::default();
    let source = Agent {
        name: "Source".into(),
        instructions: "Check records".into(),
        kind: "Research".into(),
        tools: vec!["family".into()],
        ..Default::default()
    };
    let owner = source.id.clone();
    let mut dest = Agent {
        name: "Builder".into(),
        instructions: "Build a site".into(),
        ..Default::default()
    };
    let mut run = Chat {
        agent: owner.clone(),
        ..Default::default()
    };
    s.agents.push(source.into());
    let scope = s.scoped(&run).unwrap();
    let url = "https://example.org/archive";
    let mut proposal = json!({"tool":"family","kind":"person","name":"Subject A","detail":"first record","quote":"A is a parent of B","source":url});
    let act = |v: &serde_json::Value| engine::tool(&scope, &[], v, &owner).map(|r| r.0);
    assert!(act(&proposal).is_err());
    scope
        .grants
        .sources
        .borrow_mut()
        .push(json!({"url":url,"text":"A is a parent of B."}));
    let a = act(&proposal).unwrap();
    assert_eq!(act(&proposal).unwrap()["existing"], a["id"]);
    proposal["name"] = json!("Subject B");
    let b = act(&proposal).unwrap();
    let mut relation = json!({"tool":"family","kind":"relationship","from":a["id"],"to":a["id"],"relationship":"parent","source":url,"quote":"A is a parent of B"});
    assert!(act(&relation).is_err());
    relation["to"] = b["id"].clone();
    let r = act(&relation).unwrap();
    let lib = s.ext.families.entry(owner.clone()).or_default();
    for x in [&a, &b, &r] {
        lib.apply(x).unwrap();
    }
    let link = r["id"].as_str().unwrap();
    assert!(lib.review(link).is_err());
    for x in [&a, &b, &r] {
        lib.review(x["id"].as_str().unwrap()).unwrap();
    }
    assert!(lib.links[link].confirmed);
    lib.review(a["id"].as_str().unwrap()).unwrap();
    assert!(!lib.links[link].confirmed);
    run.agent = dest.id.clone();
    s.agents.push(dest.clone().into());
    assert!(
        !s.request(&run)
            .map(|v| v.to_string())
            .unwrap_or_default()
            .contains("Subject A")
    );
    dest.policy.upstream.push(owner.clone());
    s.agents[1] = dest.clone().into();
    let req = s.request(&run).unwrap().to_string();
    assert!(req.contains("Subject A") && req.contains("provisional"));
    let mut cycle = s.agents[0].agent();
    cycle.policy.upstream.push(dest.id);
    assert!(cycle.policy.check(&cycle, &s).is_err());
    s.agents.remove(0);
    assert!(
        !s.request(&run)
            .map(|v| v.to_string())
            .unwrap_or_default()
            .contains("Subject A")
    );
}
#[test]
fn tools_respect_settings_and_code_is_a_draft() {
    let root = std::env::temp_dir().join(id());
    fs::create_dir(&root).unwrap();
    fs::write(root.join("index.html"), "old").unwrap();
    let mut c = Connection {
        id: "c".into(),
        folder: root.to_string_lossy().into_owned(),
        ..Default::default()
    };
    let scope = Scope {
        tools: vec!["code".into(), "calculate".into(), "computer".into()],
        connections: vec!["c".into()],
        ..Default::default()
    };
    let v = json!({"tool":"code","connection":"c","path":"index.html","content":"<p>Hello</p>"});
    assert_eq!(engine::website_source(&v), Some("<p>Hello</p>"));
    assert!(engine::tool(&scope, &[c.clone()], &v, "p").is_err());
    c.writable = true;
    let draft = engine::tool(&scope, &[c], &v, "p").unwrap().0;
    assert_eq!(draft["version"], engine::version("old"));
    assert_eq!(fs::read_to_string(root.join("index.html")).unwrap(), "old");
    fs::remove_dir_all(root).unwrap();
    assert_eq!(
        engine::tool(
            &scope,
            &[],
            &json!({"tool":"calculate","expression":"2*(4+5)"}),
            "p"
        )
        .unwrap()
        .0["result"],
        18.
    );
    let click = json!({"tool":"computer","action":"press","token":"x","app":"org.example.app"});
    assert!(engine::tool(&scope, &[], &click, "p").is_err());
    scope.grants.inspection.replace(Some((
        "org.example.app".into(),
        json!({"items":[{"token":"x","actions":["scroll"]}]}),
    )));
    assert!(engine::tool(&scope, &[], &click, "p").is_err());
    assert!(scope.grants.inspection.borrow().is_none());
}
#[test]
fn services_are_scoped_and_offline() {
    for input in [
        "http://example.org",
        "file:///etc/test",
        "https://user:password@example.org",
        "https://127.0.0.1/path",
        "https://example.org:6000",
    ] {
        assert!(crate::services::public_url(input).is_err())
    }
    let s=crate::mail::parse(b"Subject: example\r\nContent-Type: multipart/mixed; boundary=X\r\n\r\n--X\r\nContent-Type: text/plain\r\nContent-Disposition: attachment\r\n\r\nAttachment\r\n--X\r\nContent-Type: text/plain\r\n\r\nVisible body\r\n--X--\r\n").unwrap();
    assert!(
        !s.to_string().contains("Attachment")
            && s["body"].as_str().unwrap().contains("Visible body")
    );
    let mut store = Store::default();
    store.ext.mail.push(crate::Account {
        id: id(),
        project: "a".into(),
        ..Default::default()
    });
    store.ext.disabled.push("calculate".into());
    for k in ["a", "b"] {
        store.projects.push(Project {
            id: k.into(),
            tools: vec!["calculate".into()],
            ..Default::default()
        });
        let scope = store
            .scoped(&Chat {
                project: k.into(),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(scope.grants.mail.len(), usize::from(k == "a"));
        assert!(scope.tools.is_empty());
    }
    assert_eq!(
        serde_json::from_str::<Store>("{}")
            .unwrap()
            .ext
            .families
            .len(),
        0
    );
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn individual_file_never_creates_a_folder_grant(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(id());
    fs::create_dir(&root).unwrap();
    let file = root.join("test");
    fs::write(&file, "start").unwrap();
    cx.add_window(Desktop::new)
        .update(cx, |app, _, cx| {
            app.dispatch(Go(crate::View::Files), cx);
            app.dispatch(crate::panels::show(crate::panels::Layer::OpenPath, ""), cx);
            app.put("ext_name", file.to_string_lossy());
            app.dispatch(Save, cx);
            assert_eq!(app.selected_file().unwrap(), file.canonicalize().unwrap());
            app.dispatch(RunFile, cx);
            assert!(app.terminal.is_none());
            assert!(!app.error.is_empty());
            app.put("source", "after");
            assert!(app.selected_file().is_err());
            app.dispatch(Write, cx);
            assert_eq!(fs::read_to_string(&file).unwrap(), "after");
            fs::write(&file, "changed outside app").unwrap();
            assert!(app.selected_file().is_err());
            assert!(app.data.connections.is_empty());
        })
        .unwrap();
    fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn tabs_and_native_composition_preserve_edits(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;
    let root = std::env::temp_dir().join(id());
    fs::create_dir(&root).unwrap();
    let a = root.join("first");
    let b = root.join("second");
    fs::write(&a, "one").unwrap();
    fs::write(&b, "two").unwrap();
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |app, _, cx| {
        app.go(crate::View::Files);
        app.open_one(&b).unwrap();
        app.open_one(&a).unwrap();
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |app, w, cx| {
        app.replace_and_mark_text_in_range(None, "🎨", Some(2..2), w, cx);
        assert_eq!(app.marked_text_range(w, cx), Some(3..5));
        app.replace_text_in_range(None, "字", w, cx);
        assert_eq!(app.get("source"), "one字");
        app.dispatch(Extra(crate::Operation::SwitchFile(0)), cx);
        assert_eq!(app.file, "first");
        assert_eq!(app.get("source"), "one字");
        app.dispatch(Write, cx);
        app.dispatch(Extra(crate::Operation::SwitchFile(0)), cx);
        assert_eq!(app.get("source"), "two");
        assert_eq!(fs::read_to_string(&a).unwrap(), "one字");
        assert_eq!(app.panel.tabs.len(), 2);
        app.panel.tabs.clear();
        for path in ["one/src/main.rs", "two/src/main.rs", "two/src/lib.rs"] {
            app.panel.single = Some(root.join(path));
            app.file = path.rsplit('/').next().unwrap().to_string();
            app.track_file();
        }
        assert_eq!(
            crate::panels::FileTab::labels(&app.panel.tabs, &app.data),
            ["one/src/main.rs", "two/src/main.rs", "lib.rs"]
        );
        app.panel.tabs.remove(0);
        assert_eq!(
            crate::panels::FileTab::labels(&app.panel.tabs, &app.data),
            ["main.rs", "lib.rs"]
        );
    });
    fs::remove_dir_all(root).unwrap();
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn dependent_previews_use_saved_permissions_and_obey_pause(cx: &mut TestAppContext) {
    let window = cx.add_window(Desktop::new);
    window
        .update(cx, |app, _, _| {
            let source = Agent {
                name: "Research".into(),
                instructions: "Review sources".into(),
                ..Default::default()
            };
            let mut next = Agent {
                name: "Build".into(),
                instructions: "Prepare page".into(),
                ..Default::default()
            };
            next.policy.upstream.push(source.id.clone());
            next.policy.update_preview = true;
            let next_id = next.id.clone();
            app.data.new_chat(String::new(), source.id.clone());
            app.data.agents.extend([source.into(), next.into()]);
            let key = app.data.current.clone();
            for (paused, success, count) in [
                (true, true, 0),
                (false, false, 0),
                (false, true, 1),
                (false, true, 1),
            ] {
                app.data.paused_until = if paused { now() + 300 } else { 0 };
                app.jobs.insert(
                    key.clone(),
                    crate::Pending {
                        snapshot: None,
                        progress: Default::default(),
                        first_event: 0,
                        connections: vec![],
                        mail_start: None,
                        mail_threads: false,
                        delivery: String::new(),
                        assess_tree: false,
                        paused: Default::default(),
                        stop: Default::default(),
                        stop_cause: Default::default(),
                        start: std::time::Instant::now(),
                        started_at: 1700000002,
                        using_tools: false,
                        output: String::new(),
                        reasoning: String::new(),
                    },
                );
                app.data.ext.queue.push(app.data.chats[0].agent.clone());
                if !app.data.ext.queue.contains(&next_id) {
                    assert_eq!(app.pending_preview(), None);
                }
                assert_eq!(app.data.ext.queue.pop().unwrap(), app.data.chats[0].agent);
                app.receive(&key, Event::Request(json!({"model":"test"})));
                app.receive(&key, Event::Response("New record".into(), String::new()));
                app.receive(
                    &key,
                    Event::End(if success {
                        Ok(())
                    } else {
                        Err("failure".into())
                    }),
                );
                assert_eq!(app.data.ext.queue.len(), count);
            }
            let restored: Store =
                serde_json::from_slice(&serde_json::to_vec(&app.data).unwrap()).unwrap();
            assert_eq!(restored.ext.queue, vec![next_id.clone()]);
            let body = restored
                .request(&Chat {
                    agent: next_id,
                    ..Default::default()
                })
                .unwrap();
            assert!(body.to_string().contains("New record"));
        })
        .unwrap();
}
#[test]
fn source_scope_is_private_explicit_and_not_restored() {
    let root = std::env::temp_dir().join(id());
    let folder = root.join("src/desktop");
    fs::create_dir_all(&folder).unwrap();
    fs::write(root.join("Cargo.toml"), "").unwrap();
    for name in ["main.rs", "store.rs", ".env"] {
        fs::write(folder.join(name), "sample").unwrap();
    }
    let mut store = Store::default();
    store.enter_source(root.clone()).unwrap();
    let c = store.chat().unwrap();
    let scope = store.scoped(c).unwrap();
    for file in [".env", "../main.rs", "main.rs"] {
        let action = json!({"tool":"read_file","connection":crate::REFLECTION,"path":file});
        assert_eq!(
            engine::tool(&scope, &store.folders(&scope), &action, "").is_ok(),
            file == "main.rs"
        );
    }
    let json = serde_json::to_string(&store).unwrap();
    assert!(!json.contains(&root.to_string_lossy().into_owned()));
    let restored = serde_json::from_str::<Store>(&json).unwrap();
    assert!(restored.scoped(c).is_err());
    let unrelated = store.scoped(&Chat::default()).unwrap();
    assert!(store.folders(&unrelated).is_empty());
    fs::remove_dir_all(root).unwrap();
}
#[test]
fn search_filters_links_and_scopes_explicit_urls() {
    let base = crate::services::public_url("https://www.google.com/search?q=text").unwrap();
    let html = r#"<a href="/url?q=https%3A%2F%2Fexample.org%2Fread">Reader</a>
 <a href="/search">Next</a><a href="https://example.org/read#heading">Duplicate</a>
 <a href="http://localhost/">Local</a><a href="file:///a">File</a><a href="javascript:void(0)">Drop</a>
 <script>hidden</script>"#;
    let (body, links) = crate::services::links(&base, html, true, 10);
    assert!(!body.contains("hidden"));
    assert_eq!(
        links,
        vec![json!({"title":"Reader","url":"https://example.org/read"})]
    );
    let s = Store::default();
    let c = Chat {
        messages: vec![
            Message::new("assistant", "https://other.org".into()),
            Message::new("user", "Check https://example.org/read.".into()),
        ],
        ..Default::default()
    };
    assert_eq!(
        *s.scoped(&c).unwrap().grants.discovered.borrow(),
        vec!["https://example.org/read".to_string()]
    );
}

#[test]
fn structured_decisions_reject_ambiguous_calls_and_preserve_protocol() {
    use crate::decisions::{Call, enforced};
    assert_eq!(
        enforced(r#"{"answer":"OK"}"#).unwrap().as_deref(),
        Some("OK")
    );
    for s in [
        "OK",
        "[]",
        r#"{"answer":"ok","tool":"list_files"}"#,
        r#"{"answer":"ok","toolId":"builtin-project-files"}"#,
    ] {
        assert!(enforced(s).is_err());
    }
    let mut call = Call::default();
    call.push(&json!([{"index":0,"id":"test","function":{"name":"calculate","arguments":"{\"expression\":"}}])).unwrap();
    assert!(call.finish(true).is_err());
    call.push(&json!([{"index":0,"function":{"arguments":"\"2+2\"}"}}]))
        .unwrap();
    let action = call.finish(true).unwrap().unwrap();
    assert_eq!(action, json!({"tool":"calculate","expression":"2+2"}));
    assert!(engine::tool(&Scope::default(), &[], &action, "owner").is_err());
    let mut messages = vec![];
    call.append(&mut messages, "", &json!({"result":4}), true);
    assert_eq!(messages[1]["tool_call_id"], "test");
    let mut invalid = Call::default();
    assert!(invalid.push(&json!([{}, {}])).is_err());
    let mut malicious = Call::default();
    malicious
        .push(&json!([{"function":{"name":"calculate","arguments":{"tool":"read_file"}}}]))
        .unwrap();
    assert!(malicious.finish(false).is_err());
    let mut ollama = Call::default();
    ollama
        .push(&json!([{"function":{"name":"calculate","arguments":{"expression":"2+2"}}}]))
        .unwrap();
    assert_eq!(ollama.finish(false).unwrap(), Some(action));
}

#[cfg(unix)]
#[test]
fn checks_are_fixed_and_local_preview_requires_the_exact_folder() {
    let root = std::env::temp_dir().join(id());
    fs::create_dir(&root).unwrap();
    fs::write(root.join("index.html"), "<p>Preview</p>").unwrap();
    let conn = Connection {
        id: "folder".into(),
        folder: root.to_string_lossy().into(),
        check: vec!["/usr/bin/printf".into(), "check completed".into()],
        ..Default::default()
    };
    let mut scope = Scope {
        tools: vec!["project_checks".into(), "local_preview".into()],
        ..Default::default()
    };
    let mut check = json!({"tool":"project_checks","connection":"folder"});
    let preview = json!({"tool":"local_preview","connection":"folder","path":"index.html"});
    let use_tool =
        |s: &Scope, v: &serde_json::Value| engine::tool(s, std::slice::from_ref(&conn), v, "owner");
    assert!(use_tool(&scope, &check).is_err());
    assert!(use_tool(&scope, &preview).is_err());
    scope.connections.push(conn.id.clone());
    #[cfg(target_os = "macos")]
    {
        let (result, _) = use_tool(&scope, &check).unwrap();
        assert_eq!(result["passed"], true);
        assert_eq!(result["check"]["output"], "check completed");
    }
    #[cfg(not(target_os = "macos"))]
    assert!(use_tool(&scope, &check).is_err());
    check["command"] = json!("other");
    assert!(use_tool(&scope, &check).is_err());
    assert_eq!(
        use_tool(&scope, &preview).unwrap().1.unwrap().html,
        "<p>Preview</p>"
    );
    fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn history_selection_and_tool_preferences_stay_with_the_owner(cx: &mut TestAppContext) {
    cx.add_window(Desktop::new)
        .update(cx, |app, _, cx| {
            for name in ["one", "two"] {
                app.data.projects.push(Project {
                    id: name.into(),
                    name: name.into(),
                    tools: vec!["calculate".into()],
                    ..Default::default()
                });
                app.data.new_chat(name.into(), String::new());
            }
            let first = app.data.chats[1].id.clone();
            let second = app.data.current.clone();
            app.dispatch(Toggle("option0".into()), cx);
            assert!(
                app.data
                    .scoped(&app.data.chats[0])
                    .unwrap()
                    .tools
                    .is_empty()
            );
            assert_eq!(
                app.data.scoped(&app.data.chats[1]).unwrap().tools,
                vec!["calculate"]
            );
            app.dispatch(
                crate::panels::show(crate::panels::Layer::Records, "one"),
                cx,
            );
            app.data.chats.push(Chat {
                id: "run".into(),
                agent: "one".into(),
                ..Default::default()
            });
            for id in [first.as_str(), second.as_str(), "run"] {
                app.put(&format!("ext_record/{id}"), "true");
            }
            app.dispatch(Save, cx);
            assert!(!app.data.chats[0].archived && app.data.chats[1].archived);
            assert!(!app.data.chats[2].archived);
            app.dispatch(Choose("ext_archived".into(), "true".into()), cx);
            app.put(&format!("ext_record/{first}"), "true");
            app.dispatch(Save, cx);
            assert!(app.data.chats.iter().all(|c| !c.archived));
            app.dispatch(crate::panels::show(crate::panels::Layer::Runs, "one"), cx);
            app.put("ext_record/run", "true");
            app.put(&format!("ext_record/{first}"), "true");
            app.dispatch(Save, cx);
            assert!(app.data.chats[2].archived && !app.data.chats[1].archived);
            app.dispatch(Choose("ext_archived".into(), "true".into()), cx);
            assert!(!app.yes("ext_record/run"));
            app.put("ext_record/run", "true");
            app.dispatch(Save, cx);
            assert!(app.data.chats.iter().all(|c| !c.archived));
        })
        .unwrap();
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn context_previews_preserve_historical_scope_and_exclude_unrelated_projects(
    cx: &mut TestAppContext,
) {
    let w = cx.add_window(Desktop::new);
    w.update(cx, |app, _, cx| {
        for id in ["A", "B"] {
            app.data.projects.push(Project {
                id: id.into(),
                context: format!("private-{id}"),
                ..Default::default()
            });
        }
        app.data.ext.legacy_memory = "never sent".into();
        app.data.new_chat("B".into(), String::new());
        let foreign = app.data.current.clone();
        app.data.new_chat("A".into(), String::new());
        let chat = app.data.current.clone();
        let c = app.data.chats.iter_mut().find(|c| c.id == chat).unwrap();
        c.events
            .push(json!({"request":{"model":"previous"},"project":"B","scope":"project"}));
        c.draft = "  new question  ".into();
        app.dispatch(Open(Modal::Project, "A".into()), cx);
        app.dispatch(
            super::panels::show(super::panels::Layer::ScopePreview, "A"),
            cx,
        );
        app.put("context", "Pending change");
        app.data.ext.legacy_sections = vec![
            json!({"id":"old","name":"Unfiled projects"}),
            json!({"id":"saved","name":"Notes"}),
        ];
        app.put("name", " Studio ");
        let preview = app.context_record().unwrap();
        assert_eq!(
            preview["projectPath"],
            "Unfiled projects (default) / Studio"
        );
        assert_eq!(preview["history"], "Current chat");
        app.data
            .projects
            .iter_mut()
            .find(|p| p.id == "A")
            .unwrap()
            .legacy_section = "saved".into();
        let preview = app.context_record().unwrap();
        assert_eq!(preview["projectPath"], "Notes / Studio");
        let req = preview["request"].clone();
        assert!(!req.to_string().contains("Notes / Studio"));
        assert!(req.to_string().contains("Pending change"));
        assert_eq!(
            req["messages"].as_array().unwrap().last().unwrap()["content"],
            "new question"
        );
        assert!(!req.to_string().contains("private-B") && !req.to_string().contains("never sent"));
        app.put("ext_mode", "Last request");
        let last = app.context_record().unwrap();
        assert_eq!(last["project"], "B");
        assert_eq!(last["request"]["model"], "previous");
        {
            app.data
                .projects
                .iter_mut()
                .find(|p| p.id == "A")
                .unwrap()
                .name = "Original".into();
            let mut job = pending_turn();
            job.snapshot = app.data.request_snapshot(app.data.chat().unwrap());
            app.jobs.insert(chat.clone(), job);
            app.data
                .projects
                .iter_mut()
                .find(|p| p.id == "A")
                .unwrap()
                .name = "Renamed".into();
            app.receive(&chat, Event::Request(req.clone()));
            app.jobs.remove(&chat);
            let saved = app.context_record().unwrap();
            assert_eq!(saved["projectPath"], "Notes / Original");
            assert_eq!(saved["request"], req);
        }
        app.data
            .chats
            .iter_mut()
            .find(|c| c.id == chat)
            .unwrap()
            .events
            .push(json!({"request":{"model":"old"}}));
        assert_eq!(app.context_record().unwrap()["scope"], "legacy");
        app.put("ext_chat", foreign);
        assert!(app.context_record().is_err());
        app.put("name", "é💫");
        app.focus_field("name");
        app.put("name", "a");
        assert_eq!(app.editor.pos, 1);
    })
    .unwrap();
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn eval_edits_stay_with_agent_and_invalid_weights_fail(cx: &mut TestAppContext) {
    let w = cx.add_window(Desktop::new);
    w.update(cx, |a, _, cx| {
        for name in ["one", "two"] {
            a.data.agents.push(
                Agent {
                    id: name.into(),
                    name: name.into(),
                    ..Default::default()
                }
                .into(),
            );
        }
        a.dispatch(Go(crate::View::Evals), cx);
        assert_eq!(a.get("eval_count"), "1");
        assert!(!a.get("eval_prompt0").is_empty());
        a.evaluation("add", cx).unwrap();
        assert!(a.evaluation("save", cx).is_err());
        a.evaluation("remove/1", cx).unwrap();
        a.put("eval_prompt0", "Question");
        a.put("eval_answer0", "Answer");
        a.evaluation("save", cx).unwrap();
        a.put("eval_n0", "98");
        assert!(a.evaluation("card", cx).is_err());
        a.dispatch(Choose("eval_agent".into(), "two".into()), cx);
        assert_eq!(a.get("eval_count"), "1");
        assert_ne!(a.get("eval_prompt0"), "Question");
        a.dispatch(Choose("eval_agent".into(), "one".into()), cx);
        assert_eq!(a.get("eval_count"), "1");
        assert_eq!(a.get("eval_prompt0"), "Question");
    })
    .unwrap();
}
#[test]
fn delivery_is_local_idempotent_and_keeps_the_selected_chat() {
    let mut s = Store::default();
    for name in ["one", "two"] {
        s.projects.push(Project {
            id: name.into(),
            name: name.into(),
            ..Default::default()
        });
    }
    s.ext.mail.push(crate::Account {
        project: "one".into(),
        id: "account".into(),
        ..Default::default()
    });
    let msg =
        crate::mail::parse(b"Subject: Schedule\r\nFrom: example@example.org\r\n\r\nReport text.")
            .unwrap();
    let mut incomplete =
        crate::mail::parse(format!("Subject: Chat\r\n\r\n{}", "é".repeat(100_001)).as_bytes())
            .unwrap();
    assert_eq!(incomplete["truncated"], true);
    assert!(s.add_mail_context("account", "one", &incomplete).is_err());
    incomplete["checkpoint"] = json!("test");
    assert!(crate::mail::question(&json!({"tool":"read_mail"}), &incomplete).is_none());
    assert!(s.add_mail_context("account", "two", &msg).is_err());
    for _ in 0..2 {
        s.add_mail_context("account", "one", &msg).unwrap();
    }
    assert_eq!(s.projects[0].context.matches("Report text.").count(), 1);
    assert!(s.projects[0].context.contains("untrusted reference data"));
    assert!(s.projects[1].context.is_empty());
    let mut a = Agent::default();
    a.policy.delivery_project = "one".into();
    a.policy.mail.push("account".into());
    let agent = a.id.clone();
    s.agents.push(a.into());
    s.new_chat(String::new(), agent);
    let run = s.current.clone();
    let mut m = Message::new("assistant", "Public summary".into());
    m.reasoning = "private notes".into();
    m.event_range = Some([0, 2]);
    s.chats[0].messages.push(m);
    s.chats[0]
        .events
        .push(json!({"request":{"model":"original","prompt":"private prompt"}}));
    s.chats[0].events.push(json!({"response":"Public summary"}));
    s.new_chat("two".into(), String::new());
    let previous = s.current.clone();
    s.deliver_run(&run, "two");
    s.deliver_run(&run, "one");
    s.deliver_run(&run, "one");
    assert_eq!(s.chats.len(), 3);
    assert_eq!(s.current, previous);
    let delivered = &s.chats[0];
    assert_eq!(delivered.project, "one");
    assert_eq!(
        delivered.run_model(&delivered.messages[1]),
        Some("original")
    );
    assert!(delivered.agent.is_empty() && delivered.events.is_empty() && delivered.unread);
    assert!(
        !serde_json::to_string(delivered)
            .unwrap()
            .contains("private")
    );
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn agent_tabs_keep_focus_and_do_not_invoke_background_controls(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update(cx, |a, cx| {
        a.dispatch(Open(Modal::Agent, String::new()), cx);
        a.put("name", "Keyboard");
        a.put("instructions", "One very long instruction ".repeat(30));
    });
    cx.run_until_parked();
    for _ in 0..14 {
        if cx.update(|_, cx| app.read(cx).editor.key == "#agent-tab/Form") {
            break;
        }
        cx.update(|_, cx| assert_ne!(app.read(cx).editor.key, "#agent-tab/YAML"));
        cx.simulate_keystrokes("shift-tab");
        cx.run_until_parked();
    }
    cx.simulate_keystrokes("right");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let a = app.read(cx);
        assert!(a.yaml, "focus: {}", a.editor.key);
        assert_eq!(a.modal, Some(Modal::Agent));
        assert!(a.get("yaml").contains("Keyboard"));
        assert_eq!(a.editor.pos, 0);
        assert!(a.editor.scroll.max_offset().y > gpui::px(0.));
        assert!(a.editor.scroll.max_offset().x > gpui::px(0.));
    });
    cx.simulate_keystrokes("shift-tab");
    cx.run_until_parked();
    cx.simulate_keystrokes("home");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let a = app.read(cx);
        assert!(!a.yaml);
        assert_eq!(a.editor.key, "#agent-tab/Form");
        assert_eq!(a.get("name"), "Keyboard");
    });
    cx.simulate_keystrokes("escape");
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn nested_agent_access_preserves_the_draft_and_cancels_cleanly(cx: &mut TestAppContext) {
    use crate::panels::{Operation::*, op};
    let w = cx.add_window(Desktop::new);
    w.update(cx, |a, _, cx| {
        a.data.ext.contexts.push(crate::ContextRecord {
            id: "notes".into(),
            name: "Notes".into(),
            ..Default::default()
        });
        for id in ["owner", "other"] {
            a.data.agents.push(
                Agent {
                    id: id.into(),
                    name: id.into(),
                    instructions: "Read the notes.".into(),
                    ..Default::default()
                }
                .into(),
            );
        }
        a.dispatch(Open(Modal::Agent, "owner".into()), cx);
        a.put("name", "Unsaved");
        a.dispatch(op(EditContexts), cx);
        assert!(a.view == crate::View::Contexts);
        assert_eq!(a.get("access_agent"), "owner");
        assert_eq!(a.panel.section, "Access");
        for tab in ["Records", "Review", "Runs", "History", "New", "Access"] {
            a.dispatch(op(Section(tab.into())), cx);
            assert_eq!(a.panel.section, tab);
        }
        a.dispatch(Toggle("access_context/notes".into()), cx);
        a.dispatch(Close, cx);
        assert!(a.agent().unwrap().policy.contexts.is_empty());
        assert_eq!(a.get("name"), "Unsaved");
        a.dispatch(op(EditContexts), cx);
        a.dispatch(Toggle("access_context/notes".into()), cx);
        a.put("access_record_limit", "1024");
        a.dispatch(op(SaveAccess), cx);
        assert_eq!(a.data.agents[0].settings.name, "owner");
        assert_eq!(a.data.agents[0].settings.policy.record_limit, 1024);
        a.dispatch(Close, cx);
        assert_eq!(a.agent().unwrap().policy.contexts, ["notes"]);
        assert_eq!(a.get("record_limit"), "1024");
        a.dispatch(TabYaml, cx);
        a.put("yaml", a.get("yaml").replace("Unsaved", "Working copy"));
        a.dispatch(op(EditContexts), cx);
        a.dispatch(Toggle("access_context/notes".into()), cx);
        a.dispatch(op(SaveAccess), cx);
        a.dispatch(Choose("access_agent".into(), "other".into()), cx);
        a.dispatch(Toggle("access_context/notes".into()), cx);
        a.dispatch(op(SaveAccess), cx);
        a.dispatch(Close, cx);
        let draft = a.agent().unwrap();
        assert_eq!(draft.name, "Working copy");
        assert!(draft.policy.contexts.is_empty());
        assert!(a.data.agents[0].settings.policy.contexts.is_empty());
        assert_eq!(a.data.agents[1].settings.policy.contexts, ["notes"]);
        a.put("yaml", "name: [");
        a.dispatch(op(EditContexts), cx);
        a.dispatch(Toggle("access_context/notes".into()), cx);
        assert!(a.save_access().is_err());
        assert!(a.data.agents[0].settings.policy.contexts.is_empty());
        a.dispatch(Close, cx);
        assert_eq!(a.get("yaml"), "name: [");
    })
    .unwrap();
}
#[cfg(all(target_os = "macos", feature = "snapshots"))]
#[test]
#[ignore = "Run verify-views.py to supply the macOS layout subprocess"]
fn generate_and_repair_page() {
    for generator in ["save_page", "code"] {
        generate_and_repair_with(generator, false);
    }
    generate_and_repair_with("save_page", true);
}
#[cfg(all(target_os = "macos", feature = "snapshots"))]
fn generate_and_repair_with(generator: &'static str, catalog: bool) {
    use std::net::TcpListener;
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let responder = std::thread::spawn(move || {
        for index in 0..7 {
            answer_fixture(&listener, |body| {
                assert_eq!(body["model"], "fixture");
                match index {
 0 if catalog=>json!({"toolId":"builtin-page-app-builder","input":"Design a sample guide"}).to_string(),
 0 if generator=="code"=>json!({"tool":"code","language":"HTML","instructions":"Design a sample guide","steps":[{"action":"assert","selector":"h1","text":"Guide","visible":true}]}).to_string(),
 0=>json!({"tool":"save_page","title":"Guide","instructions":"Design a sample guide","steps":[{"action":"assert","selector":"h1","text":"Guide","visible":true}]}).to_string(),
 1|2|4=>{
 assert_eq!(body["format"],"json");
 assert_eq!(body["options"]["num_predict"],8192);
 let prompt=body["messages"][0]["content"].as_str().unwrap();
 assert!(prompt.contains("Design a sample guide")&&prompt.contains("requiredBrowserChecks")&&!prompt.contains("earlier conversation"));
 assert_eq!(prompt.contains("Horizontal document overflow"),index==2);
 assert_eq!(prompt.contains("Increase spacing"),index==4);
 let styles=if index==1 {"h1{width:600px}"}else if index==2{"h1{font-size:32px}"}else{"h1{font-size:32px;margin:24px}"};
 json!({"name":"Generated","description":"Guide","source":format!(r#"<!doctype html><html><head><meta name="viewport" content="width=device-width, initial-scale=1"><style>{styles}</style></head><body><h1>Guide</h1></body></html>"#)}).to_string()
 }
 3|5=>{
 let prompt=body["messages"][0]["content"].as_str().unwrap();
 assert_eq!(body["format"],"json");
 assert!(prompt.contains("1440")&&prompt.contains("390")&&prompt.contains("Guide")&&!prompt.contains("earlier conversation"));
 assert_eq!(prompt.contains("margin:24px"),index==5);
 if index==3 {json!({"issues":["Increase spacing around h1"]}).to_string()}else{json!({"issues":[]}).to_string()}
 }
 _=>{
 let feedback=body["messages"].as_array().unwrap().last().unwrap()["content"].to_string();
 assert!(feedback.contains("1440")&&feedback.contains("390")&&!feedback.contains("<html>"));
 "Done".into()
 }
 }
            });
        }
    });
    let (tx, rx) = async_channel::unbounded();
    let task = engine::Task {
        server,
        body: json!({"model":"fixture","messages":[{"role":"user","content":"earlier conversation"}]}),
        owner: "isolated".into(),
        connections: vec![],
        scope: Scope {
            grants: crate::Grants {
                tool_ids: [(
                    Store::default().tool_id(generator).to_owned(),
                    generator.to_owned(),
                )]
                .into(),
                ..Default::default()
            },
            tools: vec![generator.into(), "browser_checks".into()],
            steps: 1,
            minutes: 1,
            ..Default::default()
        },
        paused: Default::default(),
    };
    task.run(&tx, Cancel::default()).unwrap();
    responder.join().unwrap();
    let mut generated = 0;
    let mut reviewed = 0;
    let mut reports = vec![];
    let mut saved = 0;
    while let Ok(e) = rx.try_recv() {
        match e {
            Event::Decision(v) if v.get("designReview").is_some() => {
                reports.push(v["designReview"].clone())
            }
            Event::Decision(v) if v["purpose"] == "design_review" => reviewed += 1,
            Event::Decision(v) if v["purpose"] == generator => generated += 1,
            Event::Tool(v, page) => {
                let page = page.unwrap();
                assert_eq!(
                    page.title,
                    if generator == "save_page" && !catalog {
                        "Guide"
                    } else {
                        "Generated"
                    }
                );
                assert_eq!(page.owner, "isolated");
                let key = crate::assets::artifact_id(&page);
                assert_eq!(v["result"]["artifactId"], key);
                if generator == "code" {
                    let mut store = Store::default();
                    store.pages.push(page.clone());
                    let chat = Chat {
                        id: "isolated".into(),
                        events: vec![v.clone()],
                        ..Default::default()
                    };
                    let scope = Scope {
                        tools: vec!["browser_checks".into()],
                        ..Default::default()
                    };
                    crate::assets::restore(&store, &chat, &scope);
                    let a = json!({"tool":"browser_checks","artifactId":key,"steps":[{"action":"assert","selector":"h1","text":"Guide","visible":true}]});
                    let (report, page) = engine::tool(&scope, &[], &a, "isolated").unwrap();
                    assert!(page.is_none());
                    assert_eq!(report["passed"], true);
                }
                assert!(!page.html.contains("600px"));
                let reviews = v["result"]["review"].as_array().unwrap();
                assert!(page.html.contains("margin:24px"));
                assert_eq!(reviews.len(), 3);
                assert_eq!(v["result"]["designReviews"][0]["attempt"], 2);
                for size in reviews[2][0].as_array().unwrap() {
                    if !catalog {
                        assert_eq!(size["interactions"]["passed"], true);
                    }
                    assert!(size["issues"].as_array().unwrap().is_empty());
                }
                saved += 1;
            }
            _ => {}
        }
    }
    assert_eq!((generated, reviewed, saved), (3, 2, 1));
    assert_eq!(
        reports
            .iter()
            .map(|r| (r["stage"].as_str().unwrap(), r["status"].as_str().unwrap()))
            .collect::<Vec<_>>(),
        [
            ("layout", "failed"),
            ("layout", "passed"),
            ("model", "failed"),
            ("layout", "passed"),
            ("model", "passed")
        ]
    );
}

pub(crate) fn answer_fixture(
    listener: &std::net::TcpListener,
    respond: impl FnOnce(serde_json::Value) -> String,
) {
    use std::io::{BufRead, BufReader, Read, Write};
    let (mut connection, _) = listener.accept().unwrap();
    let mut reader = BufReader::new(&mut connection);
    let mut len = 0;
    loop {
        let mut s = String::new();
        assert!(reader.read_line(&mut s).unwrap() > 0);
        if s == "\r\n" {
            break;
        }
        if let Some(n) = s.to_lowercase().strip_prefix("content-length: ") {
            len = n.trim().parse().unwrap();
        }
    }
    let mut bytes = vec![0; len];
    reader.read_exact(&mut bytes).unwrap();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let reply = respond(body);
    let output = json!({"message":{"content":reply},"done":true}).to_string();
    write!(
        connection,
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        output.len(),
        output
    )
    .unwrap();
}

#[cfg(all(target_os = "macos", feature = "snapshots"))]
#[test]
#[ignore = "Run verify-views.py to supply the macOS layout subprocess"]
fn repair_layout_before_completion() {
    use std::net::TcpListener;
    for (tool, create, embedded) in [
        ("save_page", false, false),
        ("save_page", true, false),
        ("code", false, false),
        ("code", true, false),
        ("code", true, true),
        ("project_files", false, false),
        ("project_files", true, false),
    ] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let folder = std::env::temp_dir().join(id());
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("sample.html"), "original").unwrap();
        let draft = tool == "save_page" && create;
        let (connection, workspace) = if draft {
            crate::releases::test_page(&folder)
        } else {
            (
                Connection {
                    id: "c".into(),
                    folder: folder.display().to_string(),
                    writable: true,
                    ..Default::default()
                },
                String::new(),
            )
        };
        let drafts = crate::releases::directory();
        let page = drafts.join(&workspace).join("new.html");
        let probe = page.clone();
        let responder = std::thread::spawn(move || {
            for step in 0..3 {
                answer_fixture(&listener, |body| {
                    if step != 0 {
                        let feedback =
                            body["messages"].as_array().unwrap().last().unwrap()["content"]
                                .as_str()
                                .unwrap();
                        assert!(feedback.contains("1440") && feedback.contains("390"));
                        assert_eq!(feedback.contains("Horizontal document overflow"), step == 1);
                    }
                    let html = if step == 0 {
                        "<style>h1{width:600px}</style><h1>Sample</h1>"
                    } else {
                        "<h1>Sample</h1>"
                    };
                    let reply = if step == 2 {
                        "Done".into()
                    } else if tool == "project_files" {
                        let input = if create {
                            json!({"connectionId":"c","action":"create","path":"new.html","text":html})
                        } else {
                            json!({"connectionId":"c","action":"patch","path":"sample.html","version":engine::version("original"),"find":"original","replace":html})
                        };
                        json!({"toolId":"builtin-project-files","input":input}).to_string()
                    } else if tool == "code" && !create {
                        let mut patch = json!({"tool":"code","connection":"c","path":"sample.html","action":"patch","version":engine::version("original"),"find":"original","replace":html});
                        if step == 0 {
                            patch["steps"] = json!([{"action":"assert","selector":"h1","text":"Sample","visible":true}]);
                        }
                        patch.to_string()
                    } else if step == 0 && !embedded {
                        let steps = json!([{"action":"assert","selector":"h1","text":"Sample","visible":true}]);
                        if tool == "code" {
                            json!({"tool":tool,"path":if create{"new.html"}else{"sample.html"},"connection":"c","content":html,"create":create,"steps":steps}).to_string()
                        } else {
                            json!({"tool":tool,"title":"Sample","html":html,"steps":steps})
                                .to_string()
                        }
                    } else if tool == "code" {
                        let content = if embedded {
                            format!("const template = `<html><body>{html}</body></html>`;")
                        } else {
                            html.to_owned()
                        };
                        json!({"tool":tool,"path":if embedded {"main.js"}else if create {"new.html"} else {"sample.html"},"connection":"c","content":content,"create":create})
                        .to_string()
                    } else {
                        json!({"tool":tool,"title":"Sample","html":html}).to_string()
                    };
                    if draft && step < 2 {
                        assert!(!probe.exists());
                        let mut call: serde_json::Value = serde_json::from_str(&reply).unwrap();
                        call["workspaceId"] = json!(workspace);
                        call["connection"] = json!("c");
                        call["path"] = json!("new.html");
                        call.to_string()
                    } else {
                        reply
                    }
                });
            }
        });
        let (tx, rx) = async_channel::unbounded();
        let task = engine::Task {
            server,
            body: json!({"model":"fixture","messages":[]}),
            owner: "isolated".into(),
            connections: vec![connection],
            scope: Scope {
                grants: crate::Grants {
                    tool_ids: [(Store::default().tool_id(tool).to_owned(), tool.to_owned())].into(),
                    ..Default::default()
                },
                tools: if draft {
                    vec![
                        tool.into(),
                        "browser_checks".into(),
                        "repository_release".into(),
                    ]
                } else {
                    vec![tool.into(), "browser_checks".into(), "read_file".into()]
                },
                connections: vec!["c".into()],
                steps: 2,
                minutes: 1,
                ..Default::default()
            },
            paused: Default::default(),
        };
        task.run(&tx, Cancel::default()).unwrap();
        responder.join().unwrap();
        let mut events = vec![];
        while let Ok(e) = rx.try_recv() {
            if let Event::Tool(v, page) = e {
                events.push((v, page));
            }
        }
        assert_eq!(events.len(), 2);
        assert!(events[0].1.is_none());
        assert_eq!(events[0].0["result"]["rejected"], true);
        if !embedded && tool != "project_files" {
            for (event, _) in &events {
                for size in event["result"]["review"].as_array().unwrap() {
                    assert_eq!(size["interactions"]["passed"], true);
                }
            }
        }
        assert_eq!(events[1].1.is_some(), tool == "save_page");
        assert_eq!(events[1].0["result"]["draft"] == true, tool != "save_page");
        if draft {
            assert_eq!(events[1].0["result"]["repositoryDraft"]["created"], true);
            assert_eq!(fs::read_to_string(page).unwrap(), "<h1>Sample</h1>");
            fs::remove_dir_all(drafts).unwrap();
        } else {
            assert_eq!(events[1].0["result"]["create"] == true, create);
        }
        assert!(!folder.join("new.html").exists());
        assert!(!folder.join("main.js").exists());
        assert_eq!(
            fs::read_to_string(folder.join("sample.html")).unwrap(),
            "original"
        );
        fs::remove_dir_all(folder).unwrap();
    }
}

#[test]
fn goal_assessment_uses_selected_model_and_rejects_invalid_results() {
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
    };
    for (invalid, recovered) in [(true, false), (true, true), (false, false)] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let source = json!({"url":"https://example.org/scoped","checked":12,"text":"text hidden from reviewer"});
        let version = crate::crawler::version_id(&source);
        let fixture = std::thread::spawn(move || {
            for turn in 0i32..if invalid { 3 } else { 5 } {
                let n = turn - i32::from(!invalid);
                let (mut s, _) = listener.accept().unwrap();
                let mut reader = BufReader::new(&mut s);
                let mut size = 0;
                loop {
                    let mut line = String::new();
                    assert!(reader.read_line(&mut line).unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(length) = line.to_lowercase().strip_prefix("content-length: ") {
                        size = length.trim().parse().unwrap();
                    }
                }
                let mut bytes = vec![0; size];
                reader.read_exact(&mut bytes).unwrap();
                let req: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(req["model"], "selected");
                if n % 2 == 1 || (invalid && n == 2) {
                    assert_eq!(req["stream"], false);
                    assert_eq!(req["format"], "json");
                    assert!(req.get("tools").is_none());
                    assert!(req.to_string().contains("goal for this run"));
                    if !invalid {
                        let raw = req.to_string();
                        assert!(raw.contains(&version.to_string()));
                        assert!(raw.contains("https://example.org/scoped"));
                        assert!(!raw.contains("text hidden from reviewer"));
                    }
                }
                if n == 2 && invalid {
                    assert!(req.to_string().contains("First attempt"));
                    assert!(req.to_string().contains("previous assessment"));
                    assert_eq!(req["messages"][1]["role"], "assistant");
                } else if n == 2 {
                    assert!(req.to_string().contains("Missing evidence"));
                }
                let answer = match n {
                    -1 => json!({"tool":"hyper_web_crawler","action":"read","versionId":version})
                        .to_string(),
                    0 => "First attempt".to_string(),
                    1 if invalid => json!({"met":"perhaps"}).to_string(),
                    1 => json!({"met":false,"reason":"Missing evidence"}).to_string(),
                    2 if invalid && recovered => {
                        json!({"met":true,"reason":"Corrected format."}).to_string()
                    }
                    2 if invalid => {
                        json!({"met":true,"reason":"Uncertain","other":true}).to_string()
                    }
                    2 => "Revised answer".to_string(),
                    _ => json!({"met":true,"reason":"Evidence supplied"}).to_string(),
                };
                let body = json!({"message":{"content":answer},"done":true}).to_string();
                write!(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
            }
        });
        let task = engine::Task {
            server,
            body: json!({"model":"selected","stream":true,"messages":[]}),
            scope: Scope {
                steps: 1,
                tools: vec!["hyper_web_crawler".into()],
                grants: crate::Grants {
                    sources: std::cell::RefCell::new(vec![source]),
                    goal: "goal for this run".into(),
                    policy: crate::Policy {
                        repairs: 1,
                        ..Default::default()
                    },
                    ..Default::default()
                },
                minutes: 1,
                ..Default::default()
            },
            connections: vec![],
            owner: "local".into(),
            paused: Default::default(),
        };
        let (tx, rx) = async_channel::unbounded();
        let result = task.run(&tx, Cancel::default());
        assert_eq!(result.is_err(), invalid && !recovered);
        fixture.join().unwrap();
        let mut assessments = Vec::new();
        let mut requests = 0;
        while let Ok(event) = rx.try_recv() {
            match event {
                Event::Request(_) => requests += 1,
                Event::Decision(v) if v["goalAssessment"].is_object() => {
                    assessments.push(v["goalAssessment"]["met"].clone())
                }
                _ => {}
            }
        }
        assert_eq!(requests, if invalid { 3 } else { 5 });
        if recovered {
            assert_eq!(assessments, [true]);
        } else if invalid {
            assert!(assessments.is_empty())
        } else {
            assert_eq!(assessments, [false, true]);
        }
    }
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn disconnected_run_records_error_and_no_tool_calls(cx: &mut TestAppContext) {
    let window = cx.add_window(Desktop::new);
    window
        .update(cx, |app, _, cx| {
            let a = Agent {
                name: "Review".into(),
                instructions: "Read the record.".into(),
                ..Default::default()
            };
            let key = a.id.clone();
            app.data.agents.push(a.into());
            app.data.model.clear();
            let error = app.run(&key, true, cx).unwrap_err();
            let c = app.data.chat().unwrap();
            assert_eq!(c.agent, key);
            assert_eq!(c.error, error);
            assert_eq!(c.events.len(), 1);
            assert_eq!(c.events[0]["phase"], "setup");
            assert!(app.jobs.is_empty());
        })
        .unwrap();
}
#[test]
fn mail_checkpoints_require_current_search_success_and_local_delivery() {
    let mut s = Store::default();
    let account = crate::Account {
        id: "a".into(),
        project: "p".into(),
        ..Default::default()
    };
    s.ext.mail.push(account.clone());
    s.projects.push(Project {
        id: "p".into(),
        ..Default::default()
    });
    let mut a = Agent {
        name: "Letters".into(),
        instructions: "Check messages".into(),
        tools: vec!["search_mail".into(), "read_mail".into()],
        ..Default::default()
    };
    a.policy.mail = vec!["a".into()];
    a.policy.query = "invoice".into();
    a.policy.new_mail_only = true;
    a.policy.delivery_project = "p".into();
    let owner = a.id.clone();
    s.agents.push(a.into());
    let mut c = Chat {
        agent: owner.clone(),
        id: "run".into(),
        messages: vec![Message::new("user", "Check mail".into())],
        ..Default::default()
    };
    let scope = s.scoped(&c).unwrap();
    let read = json!({"tool":"read_mail","account":"a","input":"7"});
    let search = json!({"tool":"search_mail","account":"a","input":"invoice"});
    assert!(
        crate::mail::model_access(&scope.grants, &account, &read, |_, _, _, _, _| panic!(
            "unexpected read"
        ))
        .is_err()
    );
    let call = |scope: &Scope, action: &serde_json::Value, validity: u64| {
        crate::mail::model_access(
            &scope.grants,
            &account,
            action,
            |_, op, _, offset, folder| {
                assert_eq!(folder, "INBOX");
                if op == "search_mail" && offset == 20 {
                    Ok(json!({"messages":[],"next":null,"uidValidity":validity}))
                } else if op == "search_mail" {
                    Ok(
                        json!({"messages":[{"id":"7","receivedMs":(scope.grants.mail_progress.windows["a"].until-1)*1000}],"next":20,"uidValidity":validity}),
                    )
                } else {
                    Ok(json!({"body":"Invoice","uidValidity":validity}))
                }
            },
        )
    };
    assert_eq!(call(&scope, &search, 1).unwrap()["messages"][0]["id"], "7");
    assert!(call(&scope, &read, 2).is_err());
    let receipt = call(&scope, &read, 1).unwrap();
    c.events.push(json!({"action":read,"result":receipt}));
    c.messages.push(Message::new("assistant", "Summary".into()));
    c.error = "failed".into();
    s.chats.push(c.clone());
    s.complete_mail("run", 0, "");
    assert!(s.ext.processed_mail.is_empty());
    s.chats[0].error.clear();
    s.complete_mail("run", 0, "p");
    assert!(s.ext.processed_mail.is_empty());
    s.deliver_run("run", "p");
    s.complete_mail("run", 0, "p");
    assert_eq!(s.ext.processed_mail[&owner].len(), 1);
    let s: Store = serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap();
    assert!(!s.scoped(&c).unwrap().grants.mail_progress.enabled);
    c.messages.pop();
    let scope = s.scoped(&c).unwrap();
    let page = call(&scope, &search, 1).unwrap();
    assert_eq!(page["messages"], json!([]));
    assert!(page["next"].is_null());
    assert_eq!(page["mailPages"].as_array().unwrap().len(), 2);
    assert_eq!(page["processed"], 1);
    assert_eq!(call(&scope, &search, 2).unwrap()["messages"][0]["id"], "7");
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn code_sessions_are_private_and_reread_selected_files(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(id());
    fs::create_dir(&dir).unwrap();
    let file = dir.join("document.rs");
    fs::write(&file, "first").unwrap();
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |a, _, cx| {
        a.data.projects.push(Project {
            id: "p".into(),
            code: true,
            ..Default::default()
        });
        a.tab = Tab::Code;
        a.dispatch(New("p".into()), cx);
        assert!(a.view == crate::View::Files);
        let first = a.data.current.clone();
        a.open_one(&file).unwrap();
        a.dispatch(New("p".into()), cx);
        assert!(a.file.is_empty() && a.get("source").is_empty() && a.panel.tabs.is_empty());
        fs::write(&file, "second").unwrap();
        a.dispatch(Select(first), cx);
        assert!(a.view == crate::View::Files);
        assert_eq!(a.get("source"), "second");
        a.dispatch(Go(crate::View::Settings), cx);
        assert!(a.file.is_empty() && a.get("source").is_empty() && a.panel.tabs.is_empty());
        assert_eq!(a.back_label(), "Code");
        a.dispatch(Close, cx);
        assert_eq!(a.view, crate::View::Files);
        assert_eq!(a.file, "document.rs");
        assert!(a.divider_key("home"));
        assert_eq!(a.data.terminal_percent, 80);
        assert!(a.divider_key("down"));
        assert_eq!(a.data.terminal_percent, 78);
        assert!(!a.divider_key("escape"));
        assert_eq!(a.data.terminal_percent, 78);
        a.panel.pane_height = 200.;
        a.begin_divider(312., 1);
        a.drag_divider(312.);
        assert_eq!(a.data.terminal_percent, 78);
        a.drag_divider(322.);
        assert_eq!(a.panel.terminal_fraction(), 0.73);
        assert_eq!(a.data.terminal_percent, 78);
        a.drag_divider(510.);
        assert_eq!(a.panel.terminal_fraction(), 0.2);
        assert_eq!(a.data.terminal_percent, 78);
        assert!(a.divider_key("escape"));
        assert_eq!(a.data.terminal_percent, 78);
        a.drag_divider(500.);
        assert_eq!(a.data.terminal_percent, 78);
        assert_eq!(a.panel.terminal_fraction(), 0.78);
        a.begin_divider(312., 1);
        a.drag_divider(322.);
        a.finish_pane_drag();
        assert_eq!(a.data.terminal_percent, 73);
        a.begin_divider(312., 2);
        assert_eq!(a.data.terminal_percent, 50);
        a.panel.available = 880.;
        assert_eq!(a.workspace_width(), 387.);
        a.begin_workspace_resize(797., 1);
        a.resize_workspace(a.panel.width_offset + 797.);
        assert_eq!(a.workspace_width(), 387.);
        a.resize_workspace(a.panel.width_offset + 817.);
        assert_eq!(a.workspace_width(), 367.);
        assert_eq!(a.data.chat_fraction, 0.56);
        assert!(a.workspace_key("escape", false));
        assert_eq!(a.workspace_width(), 387.);
        assert_eq!(a.data.chat_fraction, 0.56);
        a.workspace_key("right", true);
        assert_eq!(a.workspace_width(), 337.);
        a.workspace_key("end", false);
        assert_eq!(a.workspace_width(), 280.);
        a.begin_workspace_resize(600., 1);
        a.resize_workspace(440.);
        a.finish_pane_drag();
        assert_eq!(a.data.chat_fraction, 0.5);
        assert_eq!(a.workspace_width(), 440.);
        a.panel.available = 390.;
        assert_eq!(a.workspace_width(), 390.);
    });
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn moved_history_is_visible_but_never_grants_sources_to_the_destination() {
    let dir = std::env::temp_dir().join(id());
    let (p, mut s) = Profile::open(dir.clone()).unwrap();
    for id in ["one", "two"] {
        s.projects.push(Project {
            id: id.into(),
            memory: format!("memory-{id}"),
            ..Default::default()
        });
    }
    s.new_chat("one".into(), String::new());
    let c = &mut s.chats[0];
    c.messages
        .push(Message::new("user", "https://example.org/previous".into()));
    c.messages
        .push(Message::new("assistant", "private answer".into()));
    c.events
        .push(json!({"project":"one","request":{"model":"previous"},"scope":"project"}));
    c.move_to("two");
    c.messages.push(Message::new("user", "new question".into()));
    c.move_to("two");
    p.save(&s).unwrap();
    drop(p);
    let (p, mut s) = Profile::open(dir.clone()).unwrap();
    let c = &s.chats[0];
    assert_eq!(c.messages.len(), 3);
    assert_eq!(c.events[0]["project"], "one");
    let body = s.request(c).unwrap().to_string();
    assert!(body.contains("new question") && body.contains("memory-two"));
    assert!(
        !body.contains("previous")
            && !body.contains("private answer")
            && !body.contains("memory-one")
    );
    assert!(s.scoped(c).unwrap().grants.discovered.borrow().is_empty());
    s.chats[0].context_start = None;
    p.save(&s).unwrap();
    drop(p);
    let (p, s) = Profile::open(dir.clone()).unwrap();
    assert!(s.chats[0].active_history().is_empty());
    assert_eq!(s.chats[0].events[0]["scope"], "legacy");
    drop(p);
    fs::remove_dir_all(dir).unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn review_checks_current_scope_and_records_only_the_approved_save(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(id());
    fs::create_dir_all(root.join("other")).unwrap();
    for file in ["item.txt", "other/item.txt"] {
        fs::write(root.join(file), "old").unwrap();
    }
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.data.connections.push(Connection {
            id: "folder".into(),
            folder: root.display().to_string(),
            writable: true,
            ..Default::default()
        });
        a.data.projects.push(Project {
            id: "p".into(),
            name: "Files".into(),
            tools: vec!["code".into(), "read_file".into()],
            connections: vec!["folder".into()],
            ..Default::default()
        });
        a.data.new_chat("p".into(), String::new());
        a.data.chats[0].options = Some([false; 4]);
        let act = json!({"tool":"code","path":"item.txt","connection":"folder","action":"patch","version":engine::version("old"),"find":"old","replace":"new"});
        let receipt = engine::tool(
            &a.data.scoped(&a.data.chats[0]).unwrap(),
            &a.data.connections,
            &act,
            "p",
        )
        .unwrap()
        .0;
        a.data.chats[0]
            .events
            .push(json!({"action":act,"result":receipt}));
        assert!(a.reveal_target(0).is_ok());
        a.data.projects[0].connections.clear();
        assert!(a.reveal_target(0).is_err());
        a.data.projects[0].connections.push("folder".into());
        a.data.connections[0].folder = root.join("other").display().to_string();
        assert!(a.reveal_target(0).is_err());
        assert!(a.operation(crate::Operation::Review(0), cx).is_err());
        a.data.connections[0].folder = root.display().to_string();
        a.data.projects[0].tools.retain(|tool|tool!="read_file");
        assert!(a.operation(crate::Operation::Review(0), cx).is_err());
        a.data.projects[0].tools.push("read_file".into());
        a.operation(crate::Operation::Review(0), cx).unwrap();
        assert_eq!(a.get("source"),"new");
        assert_eq!(fs::read_to_string(root.join("item.txt")).unwrap(),"old");
        assert!(a.data.chats[0].edits.is_empty());
        a.data.projects[0].connections.clear();
        assert!(a.action(Write,cx).is_err());
        assert_eq!(fs::read_to_string(root.join("item.txt")).unwrap(),"old");
        a.data.projects[0].connections.push("folder".into());
        a.dispatch(Write, cx);
        assert_eq!(fs::read_to_string(root.join("item.txt")).unwrap(), "new");
        assert_eq!(a.data.chats[0].edits.len(), 1);
        assert!(a.operation(crate::Operation::Review(0), cx).is_err());
        a.put("source", "later");
        a.dispatch(Write, cx);
        assert_eq!(a.data.chats[0].edits.len(), 1);
    });
    fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn failed_saves_keep_the_latest_draft_and_restore_only_with_a_backup(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.new_chat(String::new(), String::new());
        a.data.system = "unchanged private instructions".into();
        a.data.chats[0].draft = "saved".into();
        a.persist();
        let dir = a.profile.as_ref().unwrap().dir.clone();
        let saved = dir.join("workspace.json");
        let original = fs::read(&saved).unwrap();
        let blocked = dir.join("unavailable");
        fs::write(&blocked, "not a folder").unwrap();
        a.profile.as_mut().unwrap().dir = blocked;
        a.share = Some(crate::sharing::fixture(&a.data));
        a.data.chats[0].draft = "pending".into();
        a.persist();
        assert!(!a.recovery.failure.is_empty());
        assert!(a.share.is_none());
        a.start_network();
        assert!(a.share.is_none() && a.panel.network_error.contains("recover"));
        assert!(!a.can_close(cx));
        a.profile.as_mut().unwrap().dir = dir.clone();
        a.data.chats[0].draft = "newest".into();
        a.persist();
        assert_eq!(fs::read(&saved).unwrap(), original);
        let patch = a.unsaved().unwrap();
        assert!(patch.contains("newest"));
        assert!(!patch.contains("private instructions"));
        a.dispatch(RetrySave, cx);
        assert!(!a.dirty && a.recovery.failure.is_empty());
        assert_eq!(
            a.profile.as_ref().unwrap().load().unwrap().chats[0].draft,
            "newest"
        );
        a.data.chats[0].draft = "keep a backup".into();
        a.recovery.failure = "failed".into();
        a.dirty = true;
        assert!(a.restore_saved().is_err());
        a.dispatch(ConfirmRestore(true), cx);
        let valid = fs::read(&saved).unwrap();
        fs::write(&saved, "invalid").unwrap();
        assert!(a.restore_saved().is_err());
        assert_eq!(a.data.chats[0].draft, "keep a backup");
        fs::write(&saved, valid).unwrap();
        a.restore_saved().unwrap();
        assert_eq!(a.get("prompt"), "newest");
        assert!(!a.dirty && a.recovery.failure.is_empty());
        let backup = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .find(|e| e.file_name().to_string_lossy().starts_with("recovery-"))
            .unwrap();
        let saved: Store = serde_json::from_slice(&fs::read(backup.path()).unwrap()).unwrap();
        assert_eq!(saved.chats[0].draft, "keep a backup");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn page_results_return_to_their_chat_and_preserve_the_active_workspace(cx: &mut TestAppContext) {
    use crate::View;
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.new_chat(String::new(), String::new());
        let key = a.data.current.clone();
        a.jobs.insert(key.clone(), pending_turn());
        let update = |a: &mut Desktop, html: &str| {
            a.receive(
                &key,
                Event::Tool(
                    json!({"action":{"tool":"save_page"}}),
                    Some(Page {
                        assets: String::new(),
                        private_tree: false,
                        id: id(),
                        owner: key.clone(),
                        title: "Review".into(),
                        html: html.into(),
                    }),
                ),
            )
        };
        update(a, "<p>First</p>");
        assert_eq!(a.view, View::Page);
        let page = a.page.clone();
        a.dispatch(ToggleWorkspace, cx);
        update(a, "<p>Second</p>");
        assert_eq!(a.view, View::Chat);
        a.dispatch(ToggleWorkspace, cx);
        assert_eq!(a.view, View::Page);
        assert_eq!(a.page, page);
        a.dispatch(New(String::new()), cx);
        let other = a.data.current.clone();
        update(a, "<p>Third</p>");
        assert_eq!(a.data.current, other);
        assert_eq!(a.view, View::Chat);
        assert!(!a.open_preview());
        assert_eq!(a.data.pages.len(), 1);
        assert_eq!(a.data.pages[0].html, "<p>Third</p>");
        let saved = a.data.chats.iter().find(|c| c.id == key).unwrap();
        assert_eq!(
            saved
                .events
                .iter()
                .filter(|e| e["workspacePage"] == page && e["recordedAt"].is_i64())
                .count(),
            3
        );
        a.dispatch(Select(key.clone()), cx);
        assert_eq!(a.view, View::Page);
        assert_eq!(a.page, page);
        a.dispatch(Go(View::Files), cx);
        a.dispatch(WebMode, cx);
        assert_eq!(a.view, View::Page);
        assert_eq!(a.page, page);
        a.dispatch(ClosePage, cx);
        assert_eq!(a.view, View::Workspace);
        assert!(a.data.chat().unwrap().preview_page.is_empty());
        assert_eq!(a.data.pages.len(), 1);
        a.dispatch(SelectPage(page.clone()), cx);
        assert_eq!(a.data.chat().unwrap().preview_page, page);
        a.data
            .chats
            .iter_mut()
            .find(|c| c.id == key)
            .unwrap()
            .move_to("moved");
        assert!(!a.open_preview());
        // Return to the other chat before GPUI renders. WebKit requires the macOS main thread.
        a.dispatch(Select(other), cx);
        assert_eq!(a.view, View::Chat);
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn editor_sizes_and_nested_drafts_stay_independent(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation::*};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.dispatch(Open(Modal::Project, String::new()), cx);
        a.put("name", "Project draft");
        a.dispatch(Extra(Widen), cx);
        assert!(a.panel.wide_editor);
        a.dispatch(Extra(Show(Layer::Script, String::new())), cx);
        a.put("ext_name", "Draft tool");
        assert!(!a.panel.max_overlay && !a.panel.wide_overlay);
        a.dispatch(Extra(Widen), cx);
        a.dispatch(Extra(Expand), cx);
        assert!(a.panel.max_overlay && a.panel.wide_overlay);
        assert!(!a.panel.max);
        a.dispatch(Extra(Expand), cx);
        assert!(a.panel.wide_overlay && !a.panel.max_overlay);
        assert_eq!(a.get("ext_name"), "Draft tool");
        a.dispatch(Close, cx);
        assert_eq!(a.modal, Some(Modal::Project));
        assert!(a.panel.wide_editor && !a.panel.max);
        assert_eq!(a.get("name"), "Project draft");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn sending_requires_review_of_the_current_text_and_an_active_grant(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation::*};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        let account = crate::Account {
            id: "mail".into(),
            project: "project".into(),
            provider: "Zoho".into(),
            host: "eu".into(),
            email: "inbox@example.org".into(),
            oauth: true,
        };
        a.data.ext.mail.push(account);
        a.put("project_account", "project");
        a.operation(Show(Layer::Inbox, "mail".into()), cx).unwrap();
        a.panel.message =
            json!({"subject":"Chat","from":"sender@example.org","body":"Question","id":"11.22.33"});
        a.put("ext_reply", "Draft");
        assert!(a.operation(ReviewReply(true), cx).is_err());
        a.data.ext.reply_accounts.insert("mail".into());
        assert!(a.operation(SendReply, cx).is_err());
        a.operation(ReviewReply(true), cx).unwrap();
        a.put("ext_reply", "Changed");
        assert!(a.operation(SendReply, cx).is_err());
        a.operation(ReviewReply(true), cx).unwrap();
        a.data.ext.reply_accounts.clear();
        assert!(a.operation(SendReply, cx).is_err());
        assert!(!a.panel.busy);
        a.operation(BackMessages, cx).unwrap();
        assert_eq!(a.get("ext_review"), "");
        assert_eq!(a.get("ext_reply"), "");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn assistance_can_only_resume_its_own_authorized_chat(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        let (answer, rx) = std::sync::mpsc::channel();
        a.data.projects.push(Project {
            id: "p".into(),
            name: "Test".into(),
            tools: vec!["research_browser".into()],
            ..Default::default()
        });
        a.data.new_chat("p".into(), String::new());
        let owner = a.data.current.clone();
        a.panel.assistance.insert(
            owner.clone(),
            crate::browser::Help {saves:false,
                url: "https://example.org/".into(),
                answer,
            },
        );
        a.action(New("p".into()), cx).unwrap();
        assert!(a.action(ResumeBrowser(true), cx).is_err());
        a.action(Select(owner.clone()), cx).unwrap();
        a.action(ToggleWorkspace, cx).unwrap();
        assert_eq!(a.get("address"), "https://example.org/");
        a.put("browser_excerpt", "Shared text");
        a.data.projects[0].tools.clear();
        assert!(a.action(ResumeBrowser(true), cx).is_err());
        assert!(rx.try_recv().is_err());
        a.data.projects[0].tools.push("research_browser".into());
        a.action(ResumeBrowser(true), cx).unwrap();
        assert!(matches!(rx.try_recv().unwrap().unwrap(),crate::browser::Reply::Excerpt(t) if t=="Shared text"));
        assert!(!a.panel.assistance.contains_key(&owner));
        assert!(a.get("browser_excerpt").is_empty());
        a.action(ToggleWorkspace, cx).unwrap();
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn tool_availability_is_saved_independently_from_the_project_draft(cx: &mut TestAppContext) {
    let window = cx.add_window(Desktop::new);
    window
        .update(cx, |d, _, cx| {
            d.dispatch(Open(Modal::Project, String::new()), cx);
            d.put("name", "Draft");
            d.put("tool/save_page", "true");
            d.dispatch(d.tool_editor("save_page"), cx);
            d.dispatch(Toggle("tool_availability".into()), cx);
            assert!(d.yes("tool_availability") && d.yes("enabled"));
            d.dispatch(Toggle("enabled".into()), cx);
            assert!(d.data.available("save_page"));
            d.dispatch(Save, cx);
            assert_eq!(d.modal, Some(Modal::Project));
            assert_eq!(d.get("name"), "Draft");
            assert!(!d.data.available("save_page"));
            d.dispatch(d.tool_editor("save_page"), cx);
            assert!(d.yes("tool_availability") && !d.yes("enabled"));
            d.dispatch(Toggle("enabled".into()), cx);
            d.dispatch(Close, cx);
            assert!(!d.data.available("save_page"));
            d.dispatch(d.tool_editor("save_page"), cx);
            d.dispatch(Toggle("enabled".into()), cx);
            d.dispatch(Save, cx);
            assert!(d.data.available("save_page"));
            assert!(d.data.projects.is_empty());
        })
        .unwrap();
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn project_drafts_survive_tool_edits_and_drop_changed_access(cx: &mut TestAppContext) {
    use crate::panels::Operation::*;
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    let root = std::env::temp_dir().join(id());
    std::fs::create_dir(&root).unwrap();
    app.update_in(cx, |a, _, cx| {
        a.dispatch(Open(Modal::Project, String::new()), cx);
        let project = a.editing.clone();
        a.put("name", "Draft");
        a.put("context", "Private");
        a.put("tool/search", "true");
        a.dispatch(Extra(Widen), cx);
        a.dispatch(a.tool_editor("read_sources"), cx);
        assert_eq!(a.get("tool_seconds"), "180");
        a.put("tool_seconds", "301");
        a.dispatch(Save, cx);
        assert_eq!(a.modal, Some(Modal::Tool));
        assert!(a.data.identity("read_sources").unwrap().seconds.is_none());
        a.put("tool_seconds", "17");
        a.dispatch(Save, cx);
        assert_eq!(a.modal, Some(Modal::Project), "{}", a.error);
        a.dispatch(a.tool_editor("read_sources"), cx);
        assert_eq!(a.get("tool_seconds"), "17");
        a.dispatch(Close, cx);
        assert_eq!(a.editor.key, "#edit-tool/read_sources");
        a.dispatch(a.tool_editor("search"), cx);
        assert_eq!(a.modal, Some(Modal::Tool));
        a.put("limit", "0");
        a.dispatch(Save, cx);
        assert_eq!(a.modal, Some(Modal::Tool));
        a.put("limit", "5");
        a.dispatch(Save, cx);
        assert_eq!(a.data.ext.search_limit, Some(5));
        assert_eq!(a.editor.key, "#edit-tool/search");
        assert!(a.yes("tool/search") && a.panel.wide_editor);
        assert_eq!(a.get("limit"), "");
        a.dispatch(Extra(Section("Manage connections".into())), cx);
        a.dispatch(Open(Modal::Connection, String::new()), cx);
        a.put("folder", root.to_string_lossy());
        a.put("name", "Documents");
        let key = a.editing.clone();
        a.dispatch(Save, cx);
        assert_eq!(a.modal, Some(Modal::Project), "{}", a.error);
        assert_eq!(a.panel.section, "Manage connections");
        let grant = format!("conn/{key}");
        let stop = Cancel::default();
        a.jobs.insert(
            "synthetic".into(),
            crate::Pending {
                snapshot: None,
                progress: Default::default(),
                first_event: 0,
                connections: vec![key.clone()],
                mail_start: None,
                mail_threads: false,
                delivery: String::new(),
                assess_tree: false,
                paused: Default::default(),
                stop: stop.clone(),
                stop_cause: Default::default(),
                start: std::time::Instant::now(),
                started_at: 1700000002,
                using_tools: false,
                output: String::new(),
                reasoning: String::new(),
            },
        );
        assert!(a.yes(&grant));
        a.dispatch(Open(Modal::Connection, key.clone()), cx);
        a.put("name", "Cancelled");
        a.dispatch(Close, cx);
        assert!(a.yes(&grant));
        assert_eq!(a.data.connections[0].name, "Documents");
        a.dispatch(Save, cx);
        assert!(a.data.projects.is_empty());
        assert!(a.panel.section.is_empty());
        assert_eq!(a.modal, Some(Modal::Project));
        assert_eq!(a.get("name"), "Draft");
        assert!(a.yes(&grant));
        a.dispatch(Extra(Section("Manage connections".into())), cx);
        assert!(!stop.load(std::sync::atomic::Ordering::Acquire));
        a.dispatch(Open(Modal::Connection, key), cx);
        a.put("write_paths", ".");
        a.dispatch(Save, cx);
        assert_eq!(a.editing, project);
        assert!(stop.load(std::sync::atomic::Ordering::Acquire));
        assert!(!a.yes(&grant));
        assert_eq!(a.get("context"), "Private");
        a.dispatch(Close, cx);
        a.dispatch(Save, cx);
        let saved = a.data.project().unwrap();
        assert_eq!(saved.name, "Draft");
        assert_eq!(saved.tools, ["search"]);
        assert!(saved.connections.is_empty());
    });
    std::fs::remove_dir(root).unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn mail_connector_keeps_its_project_and_uses_the_matching_sign_in(cx: &mut TestAppContext) {
    use crate::panels::Operation::*;
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        use crate::{Account, View, mail};
        a.dispatch(Go(View::Connections), cx);
        a.dispatch(Open(Modal::Project, String::new()), cx);
        a.put("name", "Studio");
        let project = a.editing.clone();
        a.dispatch(Save, cx);
        assert_eq!(a.view, View::Connections);
        a.dispatch(Open(Modal::Connection, String::new()), cx);
        a.dispatch(Close, cx);
        assert_eq!(a.get("project_account"), project);
        for (kind, provider, host, oauth) in [
            ("Talk2Machine", "Zoho", "eu", true),
            ("Gmail", "Gmail", "imap.gmail.com", true),
            ("Zoho", "Zoho", "imap.zoho.com", false),
        ] {
            a.dispatch(Extra(MailSettings(kind.into(), String::new())), cx);
            assert!(a.mail_detail());
            if kind == "Gmail" {
                a.dispatch(Toggle("ext_oauth".into()), cx);
            }
            if kind == "Talk2Machine" {
                a.put("ext_region", "eu");
            }
            let mut account = a.mail_account(kind, project.clone()).unwrap();
            assert_eq!(mail::connector(&account), kind);
            assert_eq!(account.provider, provider);
            assert_eq!(account.oauth, oauth);
            assert_eq!(account.host, host);
            account.host = "unrelated.example.org".into();
            assert!(mail::check_binding(&account).is_err());
            a.put("password", "temporary");
            a.put("show_password", "true");
            let cancel = Cancel::default();
            a.panel.sign_in = Some(cancel.clone());
            a.dispatch(Close, cx);
            assert!(cancel.load(std::sync::atomic::Ordering::Acquire));
            assert_eq!(a.get("password"), "");
            assert!(!a.yes("show_password"));
            assert!(a.panel.sign_in.is_none());
            assert_eq!(a.get("project_account"), project);
            assert!(!a.mail_detail());
        }
        let bound = Account {
            id: "inbox".into(),
            project: project.clone(),
            email: "sample@example.org".into(),
            provider: "Gmail".into(),
            host: "imap.gmail.com".into(),
            ..Default::default()
        };
        a.data.ext.mail.push(bound);
        assert!(a.open_mail_settings("Zoho", "inbox").is_err());
        a.put("project_account", "unknown");
        assert!(a.open_mail_settings("Gmail", "inbox").is_err());
        a.put("project_account", project.clone());
        a.open_mail_settings("Gmail", "inbox").unwrap();
        a.dispatch(Extra(Show(crate::panels::Layer::Inbox, "inbox".into())), cx);
        a.dispatch(Close, cx);
        assert!(a.mail_detail());
        assert_eq!(a.get("ext_email"), "sample@example.org");
        a.put("ext_email", "different@example.org");
        assert!(a.begin_sign_in(false, cx).is_err());
        assert!(a.panel.sign_in.is_none());
        a.dispatch(Close, cx);
        let legacy = Account {
            provider: "Talk2Machine".into(),
            host: "imap.zoho.com".into(),
            oauth: true,
            ..Default::default()
        };
        assert!(mail::check_binding(&legacy).is_err());
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn automatic_replies_require_user_confirmation_outside_yaml_and_expire_on_revocation(
    cx: &mut TestAppContext,
) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.projects.push(Project {
            id: "studio".into(),
            ..Default::default()
        });
        let account = crate::Account {
            id: "box".into(),
            provider: "Zoho".into(),
            project: "studio".into(),
            email: "team@example.org".into(),
            host: "eu".into(),
            oauth: true,
        };
        a.data.ext.mail.push(account);
        a.dispatch(Open(Modal::Agent, String::new()), cx);
        let agent = a.editing.clone();
        for (k, v) in [
            ("name", "Inbox"),
            ("instructions", "Review new messages."),
            ("account/box", "true"),
            ("new_mail_only", "true"),
            ("tool/search_mail", "true"),
            ("tool/read_mail", "true"),
            ("reply_to_chat", "true"),
        ] {
            a.put(k, v);
        }
        a.dispatch(TabYaml, cx);
        assert!(a.get("yaml").contains("reply_to_chat: true"));
        a.dispatch(Save, cx);
        assert!(a.data.agents.is_empty());
        a.data.ext.reply_accounts.insert("box".into());
        a.dispatch(Save, cx);
        assert!(a.data.agents.is_empty());
        assert!(a.error.contains("Confirm"), "{}", a.error);
        a.put("confirm_replies/box", "true");
        a.dispatch(Save, cx);
        assert_eq!(a.data.agents.len(), 1, "{}", a.error);
        let mut run = Chat {
            id: "run".into(),
            agent: agent.clone(),
            messages: vec![Message::new("user", "Check mail".into())],
            ..Default::default()
        };
        let mut store: Store = serde_json::from_value(json!(&a.data)).unwrap();
        assert!(store.scoped(&run).unwrap().grants.reply_rule.is_some());
        run.messages.push(Message::new("assistant", "Done".into()));
        run.messages.push(Message::new("user", "Follow up".into()));
        assert!(store.scoped(&run).unwrap().grants.reply_rule.is_none());
        store.revoke_automatic("box");
        assert!(!store.ext.automatic.contains_key(&agent));
        assert!(!store.agents[0].settings.policy.reply_to_chat);
        run.messages.truncate(1);
        assert!(store.scoped(&run).unwrap().grants.reply_rule.is_none());
    });
}

#[test]
fn moving_items_respects_workspace_slots_and_chat_history() {
    use crate::navigation::Target;
    let mut data = Store::default();
    for (id, code) in [
        ("alpha", false),
        ("source", true),
        ("beta", false),
        ("tools", true),
        ("gamma", false),
    ] {
        data.projects.push(Project {
            id: id.into(),
            code,
            folded: true,
            legacy_section: format!("old-{id}"),
            ..Default::default()
        });
    }
    data.position_project("gamma", 0);
    data.position_project("tools", 0);
    assert_eq!(
        data.projects
            .iter()
            .map(|p| p.id.as_str())
            .collect::<Vec<_>>(),
        ["gamma", "tools", "alpha", "source", "beta"]
    );
    assert_eq!(data.projects[0].legacy_section, "old-gamma");
    for (id, project) in [
        ("one", "alpha"),
        ("two", "alpha"),
        ("three", "beta"),
        ("four", "beta"),
    ] {
        data.chats.push(Chat {
            id: id.into(),
            project: project.into(),
            messages: vec![Message::new("user", "Original".into())],
            ..Default::default()
        });
    }
    data.project = "alpha".into();
    data.current = "one".into();
    let mut target = Target {
        project: "alpha".into(),
        anchor: Some("two".into()),
        after: true,
    };
    data.move_chat("one", &target).unwrap();
    assert_eq!(data.chats[1].id, "one");
    assert_eq!(data.chat().unwrap().active_history().len(), 1);
    target.project = "beta".into();
    assert!(data.move_chat("one", &target).is_err());
    target.anchor = Some("four".into());
    target.after = false;
    data.move_chat("one", &target).unwrap();
    assert_eq!(
        data.chats.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["two", "three", "one", "four"]
    );
    assert_eq!(data.project, "beta");
    assert!(!data.project().unwrap().folded);
    assert_eq!(data.chat().unwrap().messages.len(), 1);
    assert!(data.chat().unwrap().active_history().is_empty());
    target.project = "source".into();
    target.anchor = None;
    assert!(data.move_chat("one", &target).is_err());
    assert_eq!(data.project, "beta");
    data.chats[0].agent = "agent".into();
    assert!(data.move_chat("two", &target).is_err());
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn keyboard_tabs_wrap_keep_focus_and_preserve_conversation(cx: &mut TestAppContext) {
    use crate::View;
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    let chat = app.update_in(cx, |a, _, cx| {
        a.data.new_chat(String::new(), String::new());
        a.load_draft();
        a.commit_input("prompt", "Unsent notes".into()).unwrap();
        a.focus_field("#area-tab/Chats");
        cx.notify();
        a.data.current.clone()
    });
    for (key, target) in [
        ("left", Tab::Code),
        ("right", Tab::Chats),
        ("right", Tab::Agents),
        ("end", Tab::Code),
        ("home", Tab::Chats),
    ] {
        cx.run_until_parked();
        cx.simulate_keystrokes(key);
        app.update_in(cx, |a, _, _| {
            assert_eq!(a.tab, target, "{key}");
            assert_eq!(a.editor.key, format!("#area-tab/{target:?}"));
        });
    }
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.data.current, chat);
        assert_eq!(a.get("prompt"), "Unsent notes");
        a.dispatch(Go(View::Settings), cx);
        a.focus_field("#settings-tab/Settings");
        cx.notify();
    });
    for (key, target) in [
        ("left", View::Network),
        ("home", View::Settings),
        ("right", View::Model),
        ("end", View::Network),
        ("right", View::Settings),
    ] {
        cx.run_until_parked();
        cx.simulate_keystrokes(key);
        app.update_in(cx, |a, _, _| {
            assert_eq!(a.view, target, "{key}");
            assert_eq!(a.editor.key, format!("#settings-tab/{target:?}"));
            assert_eq!(a.data.current, chat);
            assert_eq!(a.data.chat().unwrap().draft, "Unsent notes");
        });
    }
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    app.update_in(cx, |a, _, _| {
        assert!(!a.editor.key.starts_with("#settings-tab/"))
    });
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn keyboard_move_retains_focus_and_preserves_code_order(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        for (id, code) in [("first", false), ("other", true), ("second", false)] {
            a.data.projects.push(Project {
                id: id.into(),
                name: id.into(),
                code,
                ..Default::default()
            });
        }
        a.focus_field("#project/first");
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-alt-down");
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.data.projects[1].id, "other");
        assert_eq!(a.data.projects[2].id, "first");
        assert_eq!(a.editor.key, "#project/first");
        a.dispatch(Open(Modal::Project, "first".into()), cx);
        assert_eq!(a.get("position"), "2");
        a.put("position", "1");
        a.dispatch(Save, cx);
        assert_eq!(a.data.projects[0].id, "first");
        assert_eq!(a.data.projects[1].id, "other");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn dragging_between_sidebar_chats_changes_only_their_order(cx: &mut TestAppContext) {
    use gpui::{Modifiers, MouseButton, point, px};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.projects.push(Project {
            id: "studio".into(),
            name: "Studio".into(),
            ..Default::default()
        });
        for name in ["First", "Second", "Third"] {
            a.data.chats.push(Chat {
                id: name.into(),
                title: name.into(),
                project: "studio".into(),
                ..Default::default()
            });
        }
        cx.notify();
    });
    cx.run_until_parked();
    let (start, target) = cx.update(|_, cx| {
        let rows = app.read(cx).panel.chat_bounds.borrow();
        (rows["First"].center(), rows["Second"])
    });
    let end = point(target.center().x, target.bottom() - px(6.));
    let left = MouseButton::Left;
    let keys = Modifiers::default();
    cx.simulate_mouse_down(start, left, keys);
    for position in [point(start.x, start.y + px(10.)), target.center(), end] {
        cx.simulate_mouse_move(position, left, keys);
        cx.run_until_parked();
    }
    cx.simulate_mouse_up(end, left, keys);
    cx.run_until_parked();
    cx.update(|_, cx| {
        let s = &app.read(cx).data;
        assert_eq!(
            s.chats.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
            ["Second", "First", "Third"]
        );
    });
}

#[test]
fn private_threads_are_atomic_scoped_and_idempotent() {
    let mut s = Store::default();
    let mut a = Agent {
        id: "inbox".into(),
        name: "Mail".into(),
        instructions: "Read".into(),
        tools: vec!["search_mail".into(), "read_mail".into()],
        ..Default::default()
    };
    a.policy.mail = vec!["a".into()];
    a.policy.delivery_project = "p".into();
    a.policy.new_mail_only = true;
    a.policy.mail_threads = true;
    s.projects.push(Project {
        id: "p".into(),
        context: "Project notes".into(),
        ..Default::default()
    });
    s.ext.mail.push(crate::Account {
        id: "a".into(),
        project: "p".into(),
        ..Default::default()
    });
    a.validate(&s).unwrap();
    assert!(!a.policy.reply_to_chat);
    s.agents.push(a.into());
    let mut c = Chat {
        id: "run".into(),
        agent: "inbox".into(),
        messages: vec![Message::new("assistant", "Private run summary".into())],
        ..Default::default()
    };
    for (key, body) in [("m1", "Question one"), ("m2", "Question two")] {
        c.events.push(json!({"action":{"tool":"read_mail","account":"a"},"result":{"checkpoint":key,"from":"example@example.org","subject":" Chat ","body":body}}));
        let event = crate::mail::answer_question(key, body, |p| {
            assert!(p.contains(body) && !p.contains("example.org") && !p.contains("Project notes"));
            Ok(json!({"answer":format!("Response {key}")}))
        })
        .unwrap();
        c.events.push(event);
    }
    let missing = c.events.pop().unwrap();
    s.chats.push(c);
    assert!(s.deliver_threads("run", 0, "p").is_err());
    assert_eq!(s.chats.len(), 1);
    s.chats[0].events.push(missing);
    s.ext.mail[0].project = "other".into();
    assert!(s.deliver_threads("run", 0, "p").is_err());
    s.ext.mail[0].project = "p".into();
    for _ in 0..2 {
        s.deliver_threads("run", 0, "p").unwrap();
    }
    s.complete_mail("run", 0, "");
    assert_eq!(s.ext.processed_mail["inbox"].len(), 2);
    assert_eq!(s.chats.len(), 3);
    for c in &s.chats[..2] {
        assert!(c.unread && c.events.is_empty() && c.project == "p" && c.agent.is_empty());
        assert_eq!(c.title, c.messages[0].content);
        assert_eq!(
            c.messages[1].content,
            if c.title == "Question one" {
                "Response m1"
            } else {
                "Response m2"
            }
        );
        assert!(
            !serde_json::to_string(c)
                .unwrap()
                .contains("Private run summary")
        );
    }
    s.ext.mail[0].provider = "Zoho".into();
    s.ext.mail[0].oauth = true;
    s.ext.mail[0].host = "com".into();
    s.ext.mail[0].email = "account@example.org".into();
    s.ext.reply_accounts.insert("a".into());
    let tag = engine::version(&json!(["a", "INBOX", "Zoho", "10.20.30"]).to_string());
    let msg = json!({"id":"10.20.30","subject":"Chat","from":"example@example.org","body":" Third question ","folder":"INBOX"});
    let source = s.chats.last_mut().unwrap();
    let start = source.events.len();
    source.events.push(json!({"action":{"tool":"read_mail","account":"a","input":msg["id"]},"result":{"checkpoint":tag,"subject":msg["subject"],"body":msg["body"],"from":msg["from"]}}));
    source
        .events
        .push(json!({"mailThread":{"key":tag,"answer":"Third response"}}));
    s.deliver_threads("run", start, "p").unwrap();
    assert_eq!(s.saved_answer(&s.ext.mail[0], &msg), Some("Third response"));
    assert!(s.ext.deliveries.is_empty());
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn multiline_paths_do_not_submit_the_connection(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.dispatch(Open(Modal::Connection, String::new()), cx);
        a.put("readable", "");
        a.focus_field("readable");
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_input("docs");
    cx.simulate_keystrokes("enter");
    cx.simulate_input("notes");
    cx.simulate_keystrokes("home");
    cx.simulate_input("new/");
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.get("readable"), "docs\nnew/notes");
        assert_eq!(a.modal, Some(Modal::Connection));
        assert!(a.data.connections.is_empty());
        a.focus_field("write_paths");
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("first\r\nsecond".into()))
    });
    cx.simulate_keystrokes("ctrl-v");
    cx.update(|_, cx| assert_eq!(app.read(cx).get("write_paths"), "first\nsecond"));
}

#[test]
fn groups_are_initialized_once_without_granting_access() {
    let root = std::env::temp_dir().join(id());
    let (profile, mut data) = Profile::open(root.clone()).unwrap();
    assert_eq!(data.ext.groups.len(), 3);
    assert!(
        data.ext
            .groups
            .iter()
            .flat_map(|g| &g.tools)
            .all(|t| data.available(t))
    );
    assert!(data.projects.is_empty() && data.agents.is_empty());
    data.ext.groups.clear();
    profile.save(&data).unwrap();
    assert!(profile.load().unwrap().ext.groups.is_empty());
    let mut old = Store::default();
    old.ext.groups.push(crate::capabilities::Group {
        id: "custom".into(),
        name: "Web Research".into(),
        tools: vec!["document".into()],
    });
    profile.save(&old).unwrap();
    let upgraded = profile.load().unwrap();
    assert_eq!(upgraded.ext.groups.len(), 3);
    assert_eq!(upgraded.ext.groups[0].id, "custom");
    assert_eq!(upgraded.ext.groups[0].tools, ["document"]);
    drop(profile);
    fs::remove_dir_all(root).unwrap();
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn groups_reject_partial_access_and_stale_edits(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation::*, op, show};
    let window = cx.add_window(Desktop::new);
    window
        .update(cx, |d, _, cx| {
            d.dispatch(Open(Modal::Project, String::new()), cx);
            d.put("name", "A draft");
            d.data.ext.disabled.push("search".into());
            d.dispatch(op(ApplyGroup("web-research".into())), cx);
            assert!(!d.error.is_empty() && d.selected("tool/").is_empty());
            d.data.ext.disabled.clear();
            d.dispatch(op(ApplyGroup("web-research".into())), cx);
            assert_eq!(d.selected("tool/").len(), 3);
            d.dispatch(show(Layer::Group, "web-research"), cx);
            d.put("ext_name", "Revised");
            d.data.ext.groups[0].name = "Changed".into();
            d.dispatch(op(Commit), cx);
            assert!(!d.error.is_empty());
            assert_eq!(d.data.ext.groups[0].name, "Changed");
            d.dispatch(Close, cx);
            d.dispatch(show(Layer::Group, "web-research"), cx);
            d.dispatch(op(ArchiveItem), cx);
            assert_eq!(d.data.ext.groups.len(), 3);
            d.dispatch(op(ArchiveItem), cx);
            assert_eq!(d.data.ext.groups.len(), 2);
            assert_eq!(d.get("name"), "A draft");
            assert!(d.yes("tool/search"));
            assert_eq!(
                d.profile.as_ref().unwrap().load().unwrap().ext.groups.len(),
                2
            );
        })
        .unwrap();
}

#[test]
fn evidence_requires_receipts_even_if_the_answer_names_the_key() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let responder = std::thread::spawn(move || {
        for index in 0..6 {
            answer_fixture(&listener, |body| {
                let last = body["messages"]
                    .as_array()
                    .unwrap()
                    .last()
                    .map(|m| m["content"].as_str().unwrap())
                    .unwrap_or_default();
                match index {
                    0 => "arithmetic is supported".into(),
                    1 => {
                        assert!(last.contains("run_progress evidence for arithmetic"));
                        json!({"tool":"calculate","expression":"3+4"}).to_string()
                    }
                    2 => json!({"tool":"run_progress","action":"status"}).to_string(),
                    3 => {
                        assert!(last.contains("calculate"));
                        json!({"tool":"run_progress","action":"record","key":"arithmetic","status":"supported","calls":[2],"note":"note"}).to_string()
                    }
                    4 => {
                        assert!(last.contains("Call 2"));
                        json!({"tool":"run_progress","action":"record","key":"arithmetic","status":"supported","calls":[1],"note":"Sum is seven"}).to_string()
                    }
                    _ => {
                        assert!(last.contains("recorded"));
                        "Seven".into()
                    }
                }
            });
        }
    });
    let (tx, rx) = async_channel::unbounded();
    let mut scope = Scope {
        tools: vec!["run_progress".into(), "calculate".into()],
        steps: 4,
        minutes: 1,
        ..Default::default()
    };
    scope.grants.policy.evidence = vec!["arithmetic".into()];
    scope.grants.policy.repairs = 2;
    let task = engine::Task {
        server,
        body: json!({"model":"fixture","messages":[]}),
        owner: "sample".into(),
        connections: vec![],
        scope,
        paused: Default::default(),
    };
    task.run(&tx, Cancel::default()).unwrap();
    responder.join().unwrap();
    let mut records = vec![];
    while let Ok(event) = rx.try_recv() {
        if let Event::Tool(v, _) = event {
            records.push(v);
        }
    }
    assert_eq!(records.len(), 4);
    assert!(records[2]["error"].is_string());
    assert_eq!(records[3]["result"]["recorded"]["calls"], json!([1]));
}

#[test]
fn patches_require_a_unique_match_and_current_read_authority() {
    use crate::changes::proposal;
    let old = "café notes\r\naaa";
    let patch = json!({"action":"patch","version":engine::version(old),"find":"fé","replace":"sa"});
    assert_eq!(proposal(&patch, old, true).unwrap(), "casa notes\r\naaa");
    assert!(proposal(&patch, old, false).is_err());
    assert!(proposal(&patch, "café notes", true).is_err());
    for (k, v) in [
        ("content", json!("bad")),
        ("create", json!(true)),
        ("version", json!(null)),
        ("replace", json!(1)),
        ("find", json!("")),
        ("find", json!("aa")),
        ("find", json!("absent")),
        ("replace", json!("fé")),
    ] {
        let mut a = patch.clone();
        a[k] = v;
        assert!(proposal(&a, old, true).is_err(), "{k}");
    }
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn execution_editor_preserves_a_command_after_reordering(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.connections.push(Connection {
            id: "files".into(),
            folder: "/sample".into(),
            ..Default::default()
        });
        a.dispatch(Open(Modal::Connection, String::new()), cx);
        let key = a.editing.clone();
        a.put("name", "Example checks");
        a.dispatch(Choose("connection_type".into(), "Execution".into()), cx);
        a.dispatch(Choose("exec_files".into(), "files".into()), cx);
        a.dispatch(Choose("edit_commands".into(), "add".into()), cx);
        a.put("cmd_id1", "verify");
        a.put("cmd_exe1", if cfg!(windows) { r"C:\Tools\printf.exe" } else { "/usr/bin/printf" });
        a.put("cmd_args1", "%s\nexample text");
        a.dispatch(Save, cx);
        assert_eq!(a.modal, Some(Modal::Connection));
        a.dispatch(Choose("edit_commands".into(), "0".into()), cx);
        a.dispatch(Save, cx);
        assert_eq!(a.modal, None, "{}", a.error);
        a.dispatch(Open(Modal::Connection, key), cx);
        assert_eq!(a.get("connection_type"), "Execution");
        assert_eq!(a.cmd_count(), 1);
        assert_eq!(a.get("cmd_id0"), "verify");
        assert_eq!(a.get("cmd_timeout0"), "300");
        assert_eq!(a.get("cmd_args0"), "%s\nexample text");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn inactive_connections_survive_reopen_without_grants(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    let folder = std::env::temp_dir().join(id());
    let key = id();
    let selections = vec![key.clone()];
    app.update_in(cx, |a, _, cx| {
        a.data.connections.push(Connection {
            id: key.clone(),
            name: "Example".into(),
            folder: folder.display().to_string(),
            ..Default::default()
        });
        a.data.projects.push(Project {
            id: "example".into(),
            connections: selections.clone(),
            ..Default::default()
        });
        a.data.agents.push(AgentRecord::from(Agent {
            connections: selections.clone(),
            scheduled: true,
            ..Default::default()
        }));
        a.dispatch(Open(Modal::Connection, key.clone()), cx);
        assert!(a.yes("connection_enabled"));
        a.dispatch(Toggle("connection_enabled".into()), cx);
        a.dispatch(Save, cx);
        assert!(a.data.inactive(&key), "{}", a.error);
        assert!(a.data.projects.last().unwrap().connections.is_empty());
        assert!(!a.data.agents.last().unwrap().settings.scheduled);
        assert!(
            a.data
                .agents
                .last()
                .unwrap()
                .settings
                .connections
                .is_empty()
        );
        a.data = serde_json::from_slice(&serde_json::to_vec(&a.data).unwrap()).unwrap();
        let scope = Scope {
            connections: selections.clone(),
            ..Default::default()
        };
        assert!(a.data.folders(&scope).is_empty());
        a.dispatch(Open(Modal::Connection, key.clone()), cx);
        assert!(!a.yes("connection_enabled"));
        a.dispatch(Toggle("connection_enabled".into()), cx);
        a.dispatch(Save, cx);
        assert!(a.data.inactive(&key));
        std::fs::create_dir(&folder).unwrap();
        a.dispatch(Save, cx);
        assert_eq!(a.data.folders(&scope).len(), 1, "{}", a.error);
        assert!(!a.data.inactive(&key));
        assert!(a.data.projects.last().unwrap().connections.is_empty());
        assert!(!a.data.agents.last().unwrap().settings.scheduled);
    });
    std::fs::remove_dir(folder).unwrap();
}
#[test]
fn disabled_repositories_still_require_an_isolated_draft() {
    let mut data = Store::default();
    let conn = Connection {
        id: "source".into(),
        folder: "/example".into(),
        check: vec!["/usr/bin/true".into()],
        ..Default::default()
    };
    data.connections.push(conn.clone());
    data.put_connection(
        Connection {
            id: "release".into(),
            repository: Some(crate::repository::Repository {
                files: conn.id.clone(),
                checks: vec![],
                passes: 1,
            }),
            ..Default::default()
        },
        false,
    );
    let mut scope = Scope {
        connections: vec![conn.id.clone()],
        tools: vec!["project_checks".into()],
        ..Default::default()
    };
    data.grant(&Chat::default(), &mut scope).unwrap();
    assert!(crate::repository::for_check(&conn, &data.folders(&scope), &scope).is_err());
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn create_folder_requires_review_and_navigates_to_it(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    let root = std::env::temp_dir().join(id());
    fs::create_dir(&root).unwrap();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.data.connections.push(Connection {
            id: "f".into(),
            folder: root.display().to_string(),
            writable: true,
            ..Default::default()
        });
        a.data.projects.push(Project {
            id: "p".into(),
            connections: vec!["f".into()],
            tools: vec!["code".into()],
            ..Default::default()
        });
        a.data.new_chat("p".into(), String::new());
        a.data.chats[0].options = Some([false; 4]);
        let input = json!({"tool":"code","action":"mkdir","connection":"f","path":"docs"});
        let result = engine::tool(
            &a.data.scoped(&a.data.chats[0]).unwrap(),
            &a.data.connections,
            &input,
            "p",
        )
        .unwrap()
        .0;
        a.data.chats[0]
            .events
            .push(json!({"action":input,"result":result}));
        a.operation(crate::Operation::Review(0), cx).unwrap();
        assert!(a.yes("ext_is_folder") && !root.join("docs").exists());
        a.operation(crate::Operation::Commit, cx).unwrap();
        assert_eq!(a.path, "docs");
        assert!(root.join("docs").is_dir());
        assert_eq!(a.data.chats[0].edits.len(), 1);
        assert!(a.operation(crate::Operation::Review(0), cx).is_err());
        a.operation(
            crate::Operation::Show(crate::panels::Layer::NewFolder, String::new()),
            cx,
        )
        .unwrap();
        a.put("ext_name", "manual");
        a.operation(crate::Operation::Commit, cx).unwrap();
        assert!(root.join("docs/manual").is_dir());
    });
    fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn chat_actions_keep_code_separate_and_only_rename_when_asked(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.data.projects = vec![
            Project {
                id: "chat".into(),
                name: "General".into(),
                ..Default::default()
            },
            Project {
                id: "code".into(),
                name: "Code".into(),
                code: true,
                ..Default::default()
            },
        ];
        a.data.new_chat("code".into(), String::new());
        let key = a.data.current.clone();
        a.dispatch(Open(Modal::Chat, key.clone()), cx);
        a.put("destination", "chat");
        a.dispatch(Save, cx);
        assert_eq!(a.modal, Some(Modal::Chat));
        assert_eq!(a.data.project, "code");
        a.data.chats[0].title = "Updated".into();
        a.put("destination", "");
        a.dispatch(Save, cx);
        assert_eq!(a.modal, None, "{}", a.error);
        let p = a.data.project().unwrap();
        assert!(p.code && p.name == "General");
        assert_eq!(a.data.chats[0].title, "Updated");
        let project = p.id.clone();
        a.dispatch(RenameChat(key), cx);
        a.put("name", "Second title");
        a.dispatch(Save, cx);
        assert_eq!(a.data.chat().unwrap().title, "Second title");
        assert_eq!(a.data.chat().unwrap().project, project);
        a.dispatch(EditProjectTools, cx);
        assert_eq!(a.modal, Some(Modal::Project));
        assert_eq!(a.editing, project);
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn inspector_find_replaces_the_query_and_leaves_payloads_alone(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation, op, show};
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |a, _, cx| {
        a.data.new_chat(String::new(), String::new());
        a.data.chats[0].events.push(json!({"response":"one two"}));
        a.dispatch(show(Layer::Flow, &a.data.current.clone()), cx);
        assert_ne!(a.editor.key, "ext_query");
    });
    cx.run_until_parked();
    for q in ["one", "two"] {
        cx.simulate_keystrokes("ctrl-f");
        cx.simulate_input(q);
        cx.update(|_, cx| assert_eq!(app.read(cx).get("ext_query"), q));
    }
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let a = app.read(cx);
        assert!(a.get("ext_query").is_empty());
        assert_eq!(a.editor.key, "ext_query");
        assert!(a.panel.overlay == Some(Layer::Flow));
    });
    app.update_in(cx, |a, _, cx| {
        a.dispatch(op(Operation::Detail(0, "raw".into())), cx)
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-f");
    cx.update(|_, cx| assert_ne!(app.read(cx).editor.key, "ext_query"));
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn closing_a_payload_preserves_the_search_and_saved_line_setting(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation, op, show};
    cx.add_window(Desktop::new)
        .update(cx, |app, _, cx| {
            app.data.new_chat(String::new(), String::new());
            let key = app.data.current.clone();
            let source = json!({"response":"a\nb"});
            app.data.chats[0].events.push(source.clone());
            app.dispatch(show(Layer::Flow, &key), cx);
            app.put("ext_query", "a");
            app.focus_field("ext_query");
            let position = gpui::point(gpui::px(0.), gpui::px(-120.));
            app.panel.overlay_scroll.set_offset(position);
            app.dispatch(op(Operation::Detail(0, "raw".into())), cx);
            assert_ne!(app.editor.key, "ext_query");
            app.panel.detail_scroll.set_offset(position);
            assert!(app.scroll_keys("pageup"));
            assert_eq!(app.panel.overlay_scroll.offset(), position);
            app.panel.detail_scroll.set_offset(position);
            app.put("ext_match", "1");
            assert_eq!(app.panel.detail_scroll.offset().y, gpui::px(0.));
            app.dispatch(Toggle("ext_lines".into()), cx);
            app.dispatch(Close, cx);
            assert_eq!(app.panel.overlay_scroll.offset(), position);
            assert_eq!(app.editor.key, "ext_query");
            app.dispatch(Choose("ext_format".into(), "Formatted".into()), cx);
            assert_eq!(app.get("ext_query"), "a");
            assert!(app.get("ext_detail").is_empty());
            assert_eq!(app.panel.overlay, Some(Layer::Flow));
            app.dispatch(Close, cx);
            assert!(app.panel.overlay.is_none());
            app.data = serde_json::from_value(serde_json::to_value(&app.data).unwrap()).unwrap();
            assert_eq!(app.data.chats[0].events[0], source);
            app.dispatch(show(Layer::Flow, &key), cx);
            assert!(!app.yes("ext_lines"));
            assert_eq!(app.get("ext_format"), "Formatted");
            app.dispatch(Choose("ext_format".into(), "Flow".into()), cx);
            app.dispatch(Close, cx);
            app.dispatch(show(Layer::Inspect, &key), cx);
            assert_eq!(app.get("ext_format"), "Formatted");
            assert_eq!(app.data.inspection_mode, "Flow");
            let old: Store = serde_json::from_str("{}").unwrap();
            assert!(old.show_json_lines);
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn run_result_restores_tab_after_nested_record_inspection(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation, op, show};
    cx.add_window(Desktop::new)
        .update(cx, |app, _, cx| {
            app.data.new_chat(String::new(), String::new());
            let key = app.data.current.clone();
            app.dispatch(show(Layer::Inspect, &key), cx);
            app.dispatch(Choose("ext_tab".into(), "response".into()), cx);
            app.dispatch(Choose("ext_format".into(), "Raw JSON".into()), cx);
            app.dispatch(show(Layer::Flow, &key), cx);
            app.dispatch(op(Operation::Detail(0, "raw".into())), cx);
            app.dispatch(Close, cx);
            assert_eq!(app.panel.overlay, Some(Layer::Flow));
            app.dispatch(Close, cx);
            assert_eq!(app.panel.overlay, Some(Layer::Inspect));
            assert_eq!(app.get("ext_tab"), "response");
            assert_eq!(app.get("ext_format"), "Raw JSON");
            app.dispatch(Close, cx);
            assert!(app.panel.overlay.is_none());
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn deleting_a_saved_agent_requires_confirmation_and_clears_only_its_runs(cx: &mut TestAppContext) {
    cx.add_window(Desktop::new)
        .update(cx, |app, _, cx| {
            let source = Agent {
                id: "source".into(),
                name: "Source".into(),
                ..Default::default()
            };
            let mut next = Agent {
                id: "next".into(),
                name: "Review".into(),
                scheduled: true,
                ..Default::default()
            };
            next.policy.update_preview = true;
            next.policy.upstream.push(source.id.clone());
            app.data.agents = vec![source.into(), next.into()];
            app.data.ext.queue = vec!["source".into(), "next".into(), "other".into()];
            app.data.new_chat("project".into(), String::new());
            app.data.new_chat(String::new(), "next".into());
            app.data.new_chat(String::new(), "source".into());
            app.data.pages.push(Page {
                owner: "source".into(),
                title: "Report".into(),
                ..Default::default()
            });
            app.open(Modal::Agent, "source".into());
            app.dispatch(Remove, cx);
            assert_eq!(app.modal, Some(Modal::Delete));
            app.dispatch(Save, cx);
            assert_eq!(app.modal, Some(Modal::Delete));
            app.dispatch(Close, cx);
            assert_eq!(app.modal, Some(Modal::Agent));
            assert_eq!(app.data.agents.len(), 2);
            assert_eq!(app.data.chats.len(), 3);
            app.dispatch(Remove, cx);
            app.dispatch(Remove, cx);
            assert_eq!(app.data.agents.len(), 1);
            assert_eq!(app.data.chats.len(), 2);
            assert!(app.data.chats.iter().all(|c| c.agent != "source"));
            assert_eq!(app.data.ext.queue, ["other"]);
            assert!(app.data.current.is_empty());
            assert_eq!(app.data.pages.len(), 1);
            assert!(!app.data.agents[0].settings.scheduled);
            assert!(app.data.agents[0].settings.policy.upstream.is_empty());
            assert!(app.remove_saved_agent("").is_err());
        })
        .unwrap();
}

#[test]
fn mail_pages_cannot_mix_searches_or_mailbox_generations() {
    let mut list = serde_json::Value::Null;
    let first = json!({"folder":"INBOX","uidValidity":1,"query":"design","messages":[{"id":"1"}],"next":20});
    crate::mail::apply_page(&mut list, first.clone(), 0).unwrap();
    let next = json!({"folder":"INBOX","uidValidity":1,"query":"design","messages":[{"id":"1"},{"id":"2"}]});
    for field in ["folder", "query", "uidValidity"] {
        let mut wrong = next.clone();
        wrong[field] = json!("other");
        assert!(crate::mail::apply_page(&mut list, wrong, 20).is_err());
        assert_eq!(list, first);
    }
    crate::mail::apply_page(&mut list, next.clone(), 20).unwrap();
    assert_eq!(list, next);
    assert!(crate::mail::apply_page(&mut list, next, 20).is_err());
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn scoped_mail_removal_stops_at_a_failed_credential_and_can_retry(cx: &mut TestAppContext) {
    cx.add_window(Desktop::new)
        .update(cx, |a, _, _| {
            for id in ["first", "second"] {
                a.data.projects.push(Project {
                    id: id.into(),
                    ..Default::default()
                });
            }
            for (id, project) in [("a", "first"), ("b", "first"), ("c", "second")] {
                a.data.ext.mail.push(crate::Account {
                    id: id.into(),
                    project: project.into(),
                    ..Default::default()
                });
                a.data.ext.reply_accounts.insert(id.into());
            }
            let mut agent = Agent {
                id: "reader".into(),
                scheduled: true,
                ..Default::default()
            };
            agent.policy.mail.push("a".into());
            agent.policy.new_mail_only = true;
            agent.policy.delivery_project = "first".into();
            a.data.agents.push(agent.into());
            a.data.ext.queue = vec!["reader".into(), "external".into()];
            assert!(
                a.detach_mail("first", Some("c"), |_| panic!("wrong project"))
                    .is_err()
            );
            a.panel.busy = true;
            assert!(a.detach_mail("first", None, |_| panic!("busy")).is_err());
            a.panel.busy = false;
            let mut removed = vec![];
            assert!(
                a.detach_mail("first", None, |k| {
                    if k == "b" {
                        return Err("locked".into());
                    }
                    removed.push(k.to_string());
                    Ok(())
                })
                .is_err()
            );
            assert_eq!(removed, ["a"]);
            assert!(!a.data.agents[0].settings.scheduled);
            assert_eq!(a.data.ext.queue, ["external"]);
            assert_eq!(a.data.ext.mail.len(), 2);
            assert_eq!(a.data.projects.len(), 2);
            a.detach_mail("first", None, |k| {
                removed.push(k.to_string());
                Ok(())
            })
            .unwrap();
            assert_eq!(removed, ["a", "b"]);
            assert_eq!(a.data.ext.mail.len(), 1);
            assert_eq!(a.data.ext.mail[0].id, "c");
            assert!(a.data.ext.reply_accounts.contains("c"));
            assert!(!a.data.ext.reply_accounts.contains("b"));
            assert!(a.data.agents[0].settings.policy.delivery_project.is_empty());
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn project_path_editor_preserves_drafts_and_revokes_access(cx: &mut TestAppContext) {
    use crate::{View, project_paths::Action as PathAction};
    let root = std::env::temp_dir().join(id());
    std::fs::create_dir(&root).unwrap();
    cx.add_window(Desktop::new)
        .update(cx, |app, _, cx| {
            for id in ["a", "b"] {
                app.data.projects.push(Project {
                    id: id.into(),
                    ..Default::default()
                });
            }
            app.go(View::Connections);
            app.put("project_account", "a");
            app.path_action(PathAction::Open, cx).unwrap();
            app.put("path_input", root.to_str().unwrap());
            app.path_action(PathAction::Add, cx).unwrap();
            let key = app.data.connections.last().unwrap().id.clone();
            assert!(!app.data.projects[1].connections.contains(&key));
            app.put("project_account", "b");
            assert!(
                app.path_action(PathAction::Browse(key.clone(), String::new(), 0), cx)
                    .is_err()
            );
            app.put("project_account", "a");
            app.path_action(PathAction::Browse(key.clone(), String::new(), 0), cx)
                .unwrap();
            app.path_action(PathAction::New, cx).unwrap();
            app.put("file_name", "draft.md");
            app.put("file_text", "current");
            app.dispatch(Close, cx);
            assert!(app.path_dirty());
            assert!(!app.can_close(cx));
            assert!(
                app.path_action(PathAction::Remove(key.clone()), cx)
                    .is_err()
            );
            app.path_action(PathAction::SaveFile, cx).unwrap();
            assert_eq!(
                std::fs::read_to_string(root.join("draft.md")).unwrap(),
                "current"
            );
            assert!(!app.path_dirty());
            app.data.projects[1].connections.push(key.clone());
            app.path_action(PathAction::Remove(key.clone()), cx)
                .unwrap();
            assert!(
                app.path_action(PathAction::Browse(key.clone(), String::new(), 0), cx)
                    .is_err()
            );
            app.put("project_account", "b");
            app.path_action(PathAction::Browse(key.clone(), String::new(), 0), cx)
                .unwrap();
            app.path_action(PathAction::Remove(key.clone()), cx)
                .unwrap();
            assert!(app.data.configured(&key).is_none());
            assert!(root.join("draft.md").exists());
        })
        .unwrap();
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn tool_removal_checks_revision_and_preserves_drafts_on_cancel(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation::*, op, show};
    cx.add_window(Desktop::new)
        .update(cx, |app, _, cx| {
            app.data.ext.catalog.push(crate::Definition {
                id: "tool".into(),
                name: "Summary".into(),
                ..Default::default()
            });
            app.data.projects.push(Project {
                id: "first".into(),
                tools: vec!["tool".into()],
                ..Default::default()
            });
            app.data.agents.push(
                Agent {
                    id: "task".into(),
                    scheduled: true,
                    tools: vec!["tool".into()],
                    ..Default::default()
                }
                .into(),
            );
            app.dispatch(show(Layer::Script, "tool"), cx);
            app.put("ext_name", "Draft");
            app.dispatch(op(ArchiveItem), cx);
            assert!(app.removing_tool());
            app.dispatch(Save, cx);
            assert!(!app.data.ext.catalog[0].archived);
            app.dispatch(Close, cx);
            assert!(!app.removing_tool());
            assert_eq!(app.get("ext_name"), "Draft");
            app.dispatch(op(ArchiveItem), cx);
            app.data.ext.catalog[0].name = "Updated".into();
            app.dispatch(op(ArchiveItem), cx);
            assert!(!app.error.is_empty() && !app.data.ext.catalog[0].archived);
            app.dispatch(Close, cx);
            app.dispatch(Close, cx);
            app.dispatch(show(Layer::Script, "tool"), cx);
            app.dispatch(op(ArchiveItem), cx);
            app.dispatch(op(ArchiveItem), cx);
            assert!(app.data.ext.catalog[0].archived);
            assert!(app.data.projects[0].tools.is_empty());
            assert!(!app.data.agents[0].settings.scheduled);
            assert!(app.data.agents[0].settings.tools.is_empty());
            app.data.ext.contexts.push(crate::ContextRecord {
                id: "tool".into(),
                name: "Summary".into(),
                archived: true,
                ..Default::default()
            });
            app.dispatch(op(UndoTool("tool".into())), cx);
            assert!(!app.data.ext.catalog[0].archived);
            assert!(app.data.ext.contexts[0].archived);
            app.data.ext.catalog[0].archived = true;
            app.dispatch(op(RestoreContext("tool".into())), cx);
            assert!(!app.data.ext.contexts[0].archived);
            assert!(app.data.ext.catalog[0].archived);
            assert!(app.data.projects[0].tools.is_empty());
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn provider_setup_keeps_model_drafts_and_does_not_change_the_active_server(
    cx: &mut TestAppContext,
) {
    cx.add_window(Desktop::new)
        .update(cx, |app, _, cx| {
            app.go(crate::View::Model);
            let server = app.data.server.clone();
            assert_eq!(app.pull_server().unwrap(), server);
            app.put("system", "draft");
            app.put("temperature", "0.4");
            app.dispatch(Choose("provider".into(), "add-local-model".into()), cx);
            assert!(app.modal == Some(Modal::Connection));
            assert_eq!(app.get("connection_type"), "Model server");
            assert_eq!(app.editor.key, "local_endpoint");
            app.put("name", "Example");
            app.put("local_endpoint", "http://localhost:8888/v1");
            app.dispatch(Save, cx);
            assert!(app.modal.is_none(), "{}", app.error);
            assert_eq!(app.get("system"), "draft");
            assert_eq!(app.get("temperature"), "0.4");
            assert_eq!(app.data.server, server);
            assert!(app.data.model_connection.is_empty());
            let selected = app.data.connections[0].local.as_ref().unwrap().reference();
            app.receive("", Event::Models(selected, vec!["alpha".into()]));
            assert_eq!(app.data.model, "alpha");
            assert_eq!(app.get("saved_server"), app.data.connections[0].id);
            assert!(app.pull_server().is_err());
            app.dispatch(crate::panels::show(crate::panels::Layer::Model, ""), cx);
            assert!(app.panel.overlay.is_none());
            assert!(app.download("example".into(), cx).is_err());
            assert!(app.panel.download.is_none());
            app.receive("", Event::End(Err("Connection failed".into())));
            assert_eq!(app.get("saved_server"), app.data.connections[0].id);
            app.put("switch_to_custom", "true");
            app.server_check = true;
            app.put("key", "temporary input");
            app.receive("", Event::End(Err("Offline".into())));
            assert_eq!(app.data.model_connection, app.data.connections[0].id);
            assert!(app.get("saved_server").is_empty());
            assert_eq!(app.get("server"), server);
            assert!(app.get("key").is_empty());
            assert!(app.yes("server_expanded"));
            assert_eq!(app.editor.key, "server");
            assert_eq!(app.data.model, "alpha");
            assert_eq!(app.get("temperature"), "0.4");
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn agent_connector_selections_round_trip_between_form_and_yaml(cx: &mut TestAppContext) {
    cx.add_window(Desktop::new)
        .update(cx, |app, _, cx| {
            app.data.ext.mail.push(crate::Account {
                id: "first".into(),
                provider: "Gmail".into(),
                ..Default::default()
            });
            app.data.ext.mail.push(crate::Account {
                id: "second".into(),
                provider: "Gmail".into(),
                ..Default::default()
            });
            app.data.connections.push(Connection {
                id: "directory".into(),
                folder: ".".into(),
                ..Default::default()
            });
            app.dispatch(Open(Modal::Agent, String::new()), cx);
            assert!(app.yes("scheduled"));
            app.put("name", "Review");
            app.put("account/first", "true");
            app.put("conn/directory", "true");
            app.dispatch(TabYaml, cx);
            let yaml = app
                .get("yaml")
                .replace("gmail: first", "gmail: second")
                .replace("enabled: true", "enabled: false");
            app.put("yaml", yaml);
            app.dispatch(TabYaml, cx);
            assert!(!app.yaml, "{}", app.error);
            assert!(app.yes("account/second") && !app.yes("account/first"));
            assert!(app.yes("conn/directory"));
            assert!(!app.yes("scheduled"));
            assert!(app.data.agents.is_empty());
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn offline_request_leaves_chat_and_settings_drafts_intact(cx: &mut TestAppContext) {
    cx.add_window(Desktop::new)
        .update(cx, |app, _, cx| {
            app.data.model = "example".into();
            app.data.models = vec![app.data.model.clone()];
            let ticket = app.health.begin(&app.data.server);
            let prior = app.data.chats.len();
            assert!(
                app.health
                    .complete(&mut app.data, ticket, Err("Offline".into()), false)
                    .is_err()
            );
            app.put("prompt", "Unsent message");
            app.dispatch(Send, cx);
            assert!(app.jobs.is_empty());
            assert_eq!(app.data.chats.len(), prior);
            assert_eq!(app.get("prompt"), "Unsent message");
            app.go(crate::View::Model);
            app.put("server", "http://127.0.0.1:9456/v1");
            app.put("temperature", "0.3");
            let ticket = app.health.begin(&app.data.server);
            app.health
                .complete(&mut app.data, ticket, Ok(vec!["another".into()]), false)
                .unwrap();
            assert!(app.model_online());
            assert_eq!(app.data.model, "example");
            assert_eq!(app.get("server"), "http://127.0.0.1:9456/v1");
            assert_eq!(app.get("temperature"), "0.3");
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn accessible_controls_follow_the_front_dialog_and_preserve_cursor_position(
    cx: &mut TestAppContext,
) {
    use gpui::{Element, Role};
    cx.add_window(Desktop::new)
        .update(cx, |app, _, cx| {
            app.panel.behind_dialog = true;
            let covered = app.button("Save", Save, cx);
            assert_eq!(covered.a11y_role(), None);
            app.fields.borrow_mut().clear();
            app.panel.behind_dialog = false;
            app.panel.screen_reader = true;
            assert_eq!(
                app.check("enabled", "Enabled", true, cx).a11y_role(),
                Some(Role::CheckBox)
            );
            assert_eq!(app.button("Save", Save, cx).a11y_role(), Some(Role::Button));
            app.put("key", "synthetic");
            assert_eq!(
                app.input("key", "Key", "", 44., cx).a11y_role(),
                Some(Role::PasswordInput)
            );
            app.put("instructions", "Review Ω");
            assert_eq!(
                app.input("instructions", "Instructions", "", 160., cx)
                    .a11y_role(),
                Some(Role::MultilineTextInput)
            );
            assert!(app.focus_accessible_field("instructions"));
            assert_eq!(app.editor.pos, "Review Ω".len());
            app.editor.pos = 3;
            assert!(app.focus_accessible_field("instructions"));
            assert_eq!(app.editor.pos, 3);
            app.fields.borrow_mut().clear();
            assert!(!app.focus_accessible_field("key"));
            assert!(!app.focus_accessible_field("#selected-file-actions"));
            assert_eq!(app.editor.key, "instructions");
        })
        .unwrap();
}

#[cfg(all(feature = "snapshots", target_os = "macos"))]
#[gpui::test]
fn create_python_templates_preserve_files_and_require_an_explicit_tool_grant(
    cx: &mut TestAppContext,
) {
    use crate::panels::{Layer, Operation::*, op, show};
    use crate::python_tools::*;
    cx.add_window(Desktop::new)
        .update(cx, |app, _, cx| {
            app.dispatch(show(Layer::Python, ""), cx);
            assert_eq!(app.get("ext_template"), BLANK);
            app.dispatch(Choose("ext_template".into(), MARKDOWN.into()), cx);
            assert_eq!(app.get("ext_name"), MARKDOWN);
            app.put("ext_name", "../Demo");
            app.put("ext_directory", "relative");
            app.dispatch(op(Commit), cx);
            assert!(!app.error.is_empty());
            assert_eq!(app.panel.overlay, Some(Layer::Python));
            app.put("ext_directory", "");
            let key = "koala-demo".to_string();
            app.dispatch(op(Commit), cx);
            assert!(app.error.is_empty(), "{}", app.error);
            let profile = app.profile.as_ref().unwrap();
            let script = &profile
                .load()
                .unwrap()
                .ext
                .catalog
                .iter()
                .find(|d| d.id == key)
                .unwrap()
                .clone();
            assert_eq!(script.input_type, "text");
            assert_eq!(script.template, MARKDOWN);
            let mut legacy = app.data.clone();
            legacy
                .ext
                .catalog
                .iter_mut()
                .find(|d| d.id == key)
                .unwrap()
                .template
                .clear();
            profile.recognize_templates(&mut legacy);
            assert_eq!(
                legacy
                    .ext
                    .catalog
                    .iter()
                    .find(|d| d.id == key)
                    .unwrap()
                    .template,
                MARKDOWN
            );
            let file = std::path::PathBuf::from(&script.arguments[1]);
            assert_eq!(file.parent().unwrap(), profile.dir.join("scripts"));
            let original = fs::read_to_string(&file).unwrap();
            assert!(original.contains("json.load(sys.stdin)"));
            let other = profile
                .create_script(&mut app.data, "different", "../Demo", BLANK, "")
                .unwrap();
            assert_ne!(other, file);
            assert_eq!(fs::read_to_string(&file).unwrap(), original);
            assert!(fs::read_to_string(&other).unwrap().contains("Hello world"));
            let changed = legacy.ext.catalog.iter_mut().find(|d| d.id == key).unwrap();
            changed.template.clear();
            changed.arguments[1] = other.to_string_lossy().into();
            profile.recognize_templates(&mut legacy);
            assert!(
                legacy
                    .ext
                    .catalog
                    .iter()
                    .find(|d| d.id == key)
                    .unwrap()
                    .template
                    .is_empty()
            );
            assert!(
                profile
                    .create_script(&mut app.data, "different", "more", BLANK, "")
                    .is_err()
            );
            assert!(app.data.projects.iter().all(|p| !p.tools.contains(&key)));
            let mut s = app.data.clone();
            s.new_chat(String::new(), String::new());
            assert!(!s.scoped(s.chat().unwrap()).unwrap().tools.contains(&key));
            app.dispatch(show(Layer::Script, &key), cx);
            assert_eq!(app.get("ext_template"), MARKDOWN);
            assert_eq!(app.panel.script_paths, vec![file.clone()]);
            app.action(op(ToolFiles(false)), cx).unwrap();
            app.action(op(ToolFiles(true)), cx).unwrap();
            app.put("ext_arguments", "edited");
            assert!(app.action(op(ToolFiles(false)), cx).is_err());
            app.put("ext_arguments", script.arguments.join("\n"));
            app.data
                .ext
                .catalog
                .iter_mut()
                .find(|d| d.id == key)
                .unwrap()
                .seconds = 120;
            assert!(app.action(op(ToolFiles(true)), cx).is_err());
            assert_eq!(fs::read_to_string(&file).unwrap(), original);
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn save_model_settings_independently_and_reload_the_effective_request(cx: &mut TestAppContext) {
    cx.add_window(Desktop::new)
        .update(cx, |a, _, cx| {
            a.data.models = vec!["small".into(), "large".into()];
            a.data.model = "large".into();
            a.data.system = "known prompt".into();
            a.data.ext.inference = Default::default();
            a.data.new_chat(String::new(), String::new());
            a.go(crate::View::Model);
            assert_eq!(a.get("ctx"), "32768");
            a.put("ctx", "broken");
            a.put("temperature", "invalid");
            a.put("system", "new prompt");
            a.dispatch(SaveRequest("ctx"), cx);
            assert!(!a.error.is_empty());
            a.dispatch(SaveRequest("system"), cx);
            assert!(a.error.is_empty());
            assert_eq!(a.data.system, "new prompt");
            assert_eq!(a.get("ctx"), "broken");
            assert!(!a.data.ext.inference.configured);
            a.dispatch(Choose("routine".into(), "small".into()), cx);
            a.dispatch(Choose("parallel".into(), "3".into()), cx);
            a.put("ctx", "12345");
            a.dispatch(SaveRequest("ctx"), cx);
            assert!(a.error.is_empty());
            a.put("tool_limit", "bad");
            a.dispatch(Choose("request_mode".into(), "No limit".into()), cx);
            a.dispatch(SaveRequest("tool_limit"), cx);
            let saved = a.profile.as_ref().unwrap().load().unwrap();
            let chat = saved.chat().unwrap();
            assert_eq!(saved.ext.inference.routine, "small");
            assert_eq!(saved.ext.inference.parallel, 3);
            assert_eq!(saved.scoped(chat).unwrap().steps, u32::MAX);
            let req = saved.request(chat).unwrap();
            assert_eq!(req["options"]["num_ctx"], 12345);
            assert!(req["options"].get("temperature").is_none());
            a.dispatch(Choose("request_mode".into(), "Set limit".into()), cx);
            a.put("tool_limit", "0");
            a.dispatch(SaveRequest("tool_limit"), cx);
            assert!(!a.error.is_empty());
            a.put("tool_limit", "149");
            a.dispatch(SaveRequest("tool_limit"), cx);
            assert_eq!(a.data.ext.inference.tools, 149);
            a.put("temperature", "0.2");
            a.put("ctx", "invalid");
            a.dispatch(SaveRequest("advanced"), cx);
            assert!(a.error.is_empty(), "{}", a.error);
            assert_eq!(a.data.ext.inference.context, 12345);
            assert_eq!(a.data.ext.inference.temperature, 0.2);
            a.put("system", "🚀".repeat(8001));
            a.dispatch(SaveRequest("system"), cx);
            assert!(!a.error.is_empty());
            assert_eq!(a.data.system, "new prompt");
            assert_eq!(a.view, crate::View::Model);
            a.dispatch(Choose("backend".into(),"vLLM".into()),cx);
            assert_eq!(a.get("bench_url"),"http://127.0.0.1:8000/v1");
            a.data.ext.benchmarks.insert("MLX".into(),json!({"server":"http://localhost:8193/v1","model":"test-model","tasksPerHour":900,"memoryBytes":2097152}));
            a.dispatch(Choose("backend".into(),"MLX".into()),cx);
            assert_eq!(a.get("bench_url"),"http://localhost:8193/v1");
            assert_eq!(a.get("bench_model"),"test-model");
            assert_eq!(crate::model_stats::benchmark_values(&a.data.ext.benchmarks["MLX"])[5].1,"2 MiB");
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn menu_commands_use_focused_text_and_zoomed_pointer_coordinates(cx: &mut TestAppContext) {
    use crate::desktop_menu::{
        self, ActualSize, CutEdit, PasteEdit, RedoEdit, SelectEverything, UndoEdit, ZoomIn, ZoomOut,
    };
    cx.update(desktop_menu::install);
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.put("prompt", "Sample 🟠");
        a.focus_field("prompt");
        cx.notify();
    });
    cx.run_until_parked();
    cx.dispatch_action(SelectEverything);
    cx.dispatch_action(CutEdit);
    cx.update(|_, cx| assert_eq!(app.read(cx).get("prompt"), ""));
    cx.dispatch_action(UndoEdit);
    cx.update(|_, cx| assert_eq!(app.read(cx).get("prompt"), "Sample 🟠"));
    cx.dispatch_action(RedoEdit);
    cx.dispatch_action(PasteEdit);
    cx.update(|_, cx| assert_eq!(app.read(cx).get("prompt"), "Sample 🟠"));
    cx.dispatch_action(ZoomIn);
    assert!((desktop_menu::logical(gpui::px(110.)) - 100.).abs() < 0.01);
    app.update_in(cx, |a, w, cx| {
        a.data.sidebar = 280.;
        a.start_sidebar(280., 1180., false);
        a.drag(
            &gpui::MouseMoveEvent {
                position: gpui::point(gpui::px(330.), gpui::px(20.)),
                pressed_button: Some(gpui::MouseButton::Left),
                modifiers: Default::default(),
            },
            w,
            cx,
        );
        assert_eq!(a.data.sidebar, 280.);
        assert_eq!(a.navigation_width(1180.), 300.);
        assert!(a.end_sidebar(false));
        assert_eq!(a.data.sidebar, 300.);
    });
    cx.dispatch_action(ZoomOut);
    cx.dispatch_action(ActualSize);
    assert_eq!(desktop_menu::px(100.), gpui::px(100.));
    cx.update(|_, cx| assert_eq!(app.read(cx).get("prompt"), "Sample 🟠"));
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn saved_email_answer_requires_the_original_message_project_and_model_turn(
    cx: &mut TestAppContext,
) {
    use crate::{
        Account, View,
        panels::{Layer, Operation::*, op, show},
        zoho::replies,
    };
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx,|a,_,cx|{
    let account=Account{id:"inbox".into(),project:"studio".into(),provider:"Zoho".into(),oauth:true,email:"inbox@example.org".into(),host:"com".into()};
    a.dispatch(Go(View::Connections),cx);
    a.data.projects.push(Project{id:"studio".into(),name:"Design".into(),..Default::default()});
    a.data.ext.mail.push(account.clone());
    a.data.ext.reply_accounts.insert(account.id.clone());
    a.put("project_account","studio");
    a.dispatch(op(MailSettings("Talk2Machine".into(),account.id.clone())),cx);
    a.dispatch(show(Layer::Inbox,&account.id),cx);
    let msg=json!({"id":"11.22.33","from":"sender@example.org","subject":"Chat","body":"Next step?"});
    a.panel.message=msg.clone();
    let answer="Review the plan.";
    let stamp=replies::approval(&account,&msg,answer);
    a.put("ext_trace",json!({"request":{"messages":[{"content":replies::prompt(&msg).unwrap()}]},"answer":answer,"response":{"message":{"content":answer}}}).to_string());
    a.put("ext_answer_stamp",&stamp);
    a.put("ext_reply","Edited");
    let previous=a.data.chats.len();
    a.dispatch(op(SaveAnswer),cx);
    assert_eq!(a.data.chats.len(),previous);
    a.put("ext_reply",answer);
    a.dispatch(op(SaveAnswer),cx);
    assert_eq!(a.data.chats.len(),previous+1,"{}",a.error);
    assert!(a.get("ext_trace").is_empty());
    let mut s:Store=serde_json::from_slice(&serde_json::to_vec(&a.data).unwrap()).unwrap();
    assert_eq!(s.saved_answer(&account,&msg),Some(answer));
    assert_eq!(s.chats[0].events[0]["request"]["messages"][0]["content"],replies::prompt(&msg).unwrap());
    let mut other=msg.clone();other["body"]=json!("Different");
    assert!(s.saved_answer(&account,&other).is_none());
    s.chats[0].project="other".into();
    assert!(s.saved_answer(&account,&msg).is_none());
    s.chats[0].project="studio".into();
    s.chats[0].messages[1].content.push('!');
    assert!(s.saved_answer(&account,&msg).is_none());
    a.data.ext.reply_accounts.clear();
    a.dispatch(op(UseAnswer),cx);assert!(a.get("ext_reply").is_empty());
    a.data.ext.reply_accounts.insert(account.id.clone());
    a.dispatch(op(UseAnswer),cx);assert_eq!(a.get("ext_reply"),answer);assert_eq!(a.get("ext_review"),stamp);
    assert!(a.data.ext.deliveries.is_empty());assert!(!a.panel.busy);
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn failure_details_are_scoped_to_the_failed_turn_and_dismissal_keeps_the_record(
    cx: &mut TestAppContext,
) {
    use crate::panels::{Layer, Operation::*, op};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.new_chat(String::new(), String::new());
        let c = &mut a.data.chats[0];
        let id = c.id.clone();
        c.error = "Invalid action.".into();
        let failure = json!({"error":c.error});
        c.events = vec![
            json!({"request":{"model":"local"}}),
            json!({"response":"First"}),
            json!({"request":{"model":"local"}}),
            failure.clone(),
        ];
        assert!(c.failed_response().is_none());
        c.events.insert(3, json!({"response":""}));
        assert_eq!(c.failed_response(), Some(3));
        let records = c.events.clone();
        a.dispatch(op(ShowFailure(id.clone(), true)), cx);
        assert!(a.panel.overlay == Some(Layer::Flow));
        assert_eq!(a.get("ext_detail"), "response");
        assert_eq!(a.get("ext_index"), "3");
        a.dispatch(Close, cx);
        assert!(a.panel.overlay.is_none());
        a.dispatch(op(ShowFailure(id.clone(), false)), cx);
        assert_eq!(a.get("ext_detail"), "error");
        assert_eq!(a.get("ext_index"), "4");
        a.dispatch(Close, cx);
        a.data.chats[0].messages.push(Message {
            incomplete: true,
            saved_error: "Invalid action.".into(),
            event_range: Some([2, 5]),
            ..Default::default()
        });
        a.dispatch(op(ShowSavedFailure(id.clone(), 0, 4)), cx);
        assert!(a.panel.overlay == Some(Layer::Flow));
        assert_eq!(a.get("ext_index"), "4");
        a.dispatch(Close, cx);
        assert_eq!(a.editor.key, format!("#saved-failure/{id}/0/4"));
        a.dispatch(op(ShowSavedFailure(id.clone(), 0, 3)), cx);
        assert!(a.panel.overlay.is_none());
        a.dispatch(op(DismissFailure(id.clone())), cx);
        assert_eq!(a.data.chats[0].events, records);
        assert_eq!(a.data.chats[0].error, "Invalid action.");
        assert_eq!(a.panel.hidden_error.as_ref().unwrap().0, id);
        a.data.new_chat(String::new(), String::new());
        a.dispatch(op(ShowFailure(id, true)), cx);
        assert!(a.panel.overlay.is_none());
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn project_menu_keyboard_and_history_stay_with_the_selected_owner(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation::Dropdown, op};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        for k in ["one", "two"] {
            a.data.projects.push(Project {
                id: k.into(),
                name: "Same title".into(),
                ..Default::default()
            });
            a.data.new_chat(k.into(), String::new());
        }
        a.dispatch(op(Dropdown("project/one".into())), cx);
        assert!(a.row_menu_key("end", false, cx));
        assert!(a.row_menu_key("enter", false, cx));
        assert!(a.panel.overlay == Some(Layer::Records));
        assert_eq!(a.panel.key, "one");
        assert_eq!(
            a.data
                .chats
                .iter()
                .filter(|c| c.in_history(Layer::Records, &a.panel.key, false))
                .count(),
            1
        );
        assert_eq!(a.data.project, "two");
        a.dispatch(Close, cx);
        a.dispatch(op(Dropdown("project/two".into())), cx);
        assert!(a.row_menu_key("escape", false, cx));
        assert!(a.panel.dropdown.is_empty());
        assert_eq!(a.editor.key, "#row-menu/project/two");
        a.fields.replace(vec![
            "#previous".into(),
            "#row-menu/project/two".into(),
            "#next".into(),
        ]);
        for (shift, expected) in [(true, "#previous"), (false, "#next")] {
            a.dispatch(op(Dropdown("project/two".into())), cx);
            assert!(a.row_menu_key("tab", shift, cx));
            assert!(a.panel.dropdown.is_empty());
            assert_eq!(a.editor.key, expected);
        }
        a.dispatch(op(Dropdown("project/one".into())), cx);
        assert!(a.row_menu_key("enter", false, cx));
        assert!(a.modal == Some(Modal::Project));
        assert_eq!(a.editing, "one");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn latest_generated_file_cannot_replace_a_draft_or_open_across_chats(cx: &mut TestAppContext) {
    use crate::{
        View,
        panels::{Operation::OpenGenerated, op},
    };
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx,|a,_,cx|{
   a.data=Store::default();
   a.data.new_chat(String::new(),String::new());
   let chat=a.data.current.clone();
   a.go(View::Files);
   let mut stale=None;
   for source in ["first","second"]{
       let mut e=json!({"action":{"tool":"code"},"result":{"program":{"language":"Rust","filename":"main.rs","source":source}}});
       a.profile.as_ref().unwrap().save_program(&chat,&mut e).unwrap();
       a.data.chats[0].events.push(e);
       if stale.is_none(){stale=a.generated_candidate();}
   }
   let (owner,i,folder)=stale.unwrap();
   a.dispatch(op(OpenGenerated(owner,i,folder)),cx);
   assert!(a.file.is_empty());
   let (owner,i,folder)=a.generated_candidate().unwrap();
   assert_eq!(a.reveal_target(i).unwrap().file_name().unwrap(),"main.rs");
   let open=op(OpenGenerated(owner,i,folder));
   a.dispatch(open.clone(),cx);
   assert_eq!(a.get("source"),"second","{}",a.error);
   assert!(a.generated_candidate().is_none());
   a.put("source","draft");
   a.dispatch(open.clone(),cx);
   assert_eq!(a.get("source"),"draft");
   a.put("source","second");
   a.data.new_chat(String::new(),String::new());
   a.go(View::Files);
   assert!(a.generated_candidate().is_none());
   assert!(a.action(open,cx).is_err());
 });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn mailbox_selector_preserves_other_providers_and_resets_consent_on_switch(
    cx: &mut TestAppContext,
) {
    use crate::{
        Account,
        panels::{Operation::Provider, op},
    };
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        for (id, provider) in [("one", "Zoho"), ("two", "Zoho"), ("third", "Gmail")] {
            a.data.ext.mail.push(Account {
                id: id.into(),
                email: format!("{id}@example.org"),
                provider: provider.into(),
                ..Default::default()
            });
        }
        a.dispatch(Open(Modal::Agent, String::new()), cx);
        a.dispatch(op(Provider("gmail".into())), cx);
        a.dispatch(op(Provider("zoho".into())), cx);
        assert_eq!(a.selected("account/"), ["third"]);
        let pick = |v: &str| Choose("mail_account/zoho".into(), v.into());
        a.dispatch(pick("account/one"), cx);
        a.put("mailbox", "Design");
        a.put("confirm_replies/one", "true");
        a.put("reply_to_chat", "true");
        a.dispatch(pick("account/third"), cx);
        assert!(a.yes("account/one"));
        assert!(a.yes("reply_to_chat"));
        a.dispatch(pick("account/two"), cx);
        assert_eq!(a.get("mailbox"), "INBOX");
        assert!(!a.yes("confirm_replies/one") && !a.yes("reply_to_chat"));
        assert!(a.yes("account/third") && a.yes("account/two") && !a.yes("account/one"));
        a.dispatch(pick("multiple"), cx);
        a.dispatch(Toggle("account/one".into()), cx);
        assert_eq!(a.selected("account/").len(), 3);
        a.dispatch(pick("account/one"), cx);
        assert!(a.yes("account/third") && !a.yes("account/two") && a.yes("account/one"));
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn sidebar_respects_viewport_drag_offset_cancel_reset_and_keyboard(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.navigation_width(1180.), 300.);
        assert_eq!(a.navigation_width(700.), 280.);
        assert_eq!(a.navigation_width(601.), 241.);
        assert!(!a.sidebar_key("right", false, 600.));
        a.start_sidebar(303., 1180., false);
        a.drag_sidebar(423., 1180.);
        assert_eq!(a.navigation_width(1180.), 420.);
        assert!(a.sidebar_key("escape", false, 1180.));
        assert_eq!(a.navigation_width(1180.), 300.);
        a.start_sidebar(297., 1180., false);
        a.drag_sidebar(700., 1180.);
        assert!(a.end_sidebar(false));
        assert_eq!(a.data.sidebar, 520.);
        assert_eq!(a.navigation_width(700.), 340.);
        assert_eq!(a.navigation_width(1180.), 520.);
        assert!(a.sidebar_key("left", true, 700.));
        assert_eq!(a.data.sidebar, 290.);
        assert!(a.sidebar_key("end", false, 700.));
        assert_eq!(a.data.sidebar, 340.);
        a.start_sidebar(340., 700., true);
        assert_eq!(a.navigation_width(700.), 280.);
        assert_eq!(a.navigation_width(1180.), 300.);
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("home shift-right right");
    cx.update(|_, cx| assert_eq!(app.read(cx).data.sidebar, 280.));
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn manual_page_recovery_on_selection_respects_hiding_and_assistance(cx: &mut TestAppContext) {
    use crate::View;
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        let site = "https://example.org/library";
        let task = "https://example.org/task";
        a.data.new_chat(String::new(), String::new());
        let owner = a.data.current.clone();
        a.platform
            .locations
            .remember(a.profile.as_ref().unwrap(), &a.data, Some(site));
        a.dispatch(New(String::new()), cx);
        let other = a.data.current.clone();
        assert_eq!(a.get("address"), "");
        assert!(!a.open_preview());
        a.dispatch(Select(owner.clone()), cx);
        assert_eq!(a.view, View::Workspace);
        assert_eq!(a.get("address"), site);
        a.dispatch(ToggleWorkspace, cx);
        a.dispatch(Select(other.clone()), cx);
        a.dispatch(Select(owner.clone()), cx);
        assert_eq!(a.view, View::Chat);
        assert_eq!(a.get("address"), "");
        a.dispatch(ToggleWorkspace, cx);
        assert_eq!(a.get("address"), site);
        a.dispatch(ToggleWorkspace, cx);
        a.panel.assistance.insert(
            owner.clone(),
            crate::browser::Help {
                saves: false,
                url: task.into(),
                answer: std::sync::mpsc::channel().0,
            },
        );
        a.dispatch(ToggleWorkspace, cx);
        assert_eq!(a.get("address"), task);
        a.dispatch(ClosePage, cx);
        assert_eq!(a.platform.locations.get(&a.data), Some(site));
        a.panel.assistance.remove(&owner);
        a.dispatch(Choose("workspace_page".into(), "web".into()), cx);
        assert_eq!(a.get("address"), site);
        a.dispatch(ClosePage, cx);
        assert_eq!(a.platform.locations.get(&a.data), None);
        assert_eq!(a.get("address"), "");
        a.dispatch(ToggleWorkspace, cx);
        assert_eq!(a.view, View::Chat);
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn address_edit_escape_and_blank_blur_restore_only_the_active_owner(cx: &mut TestAppContext) {
    use crate::View;
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    let site = "https://example.org/library";
    app.update_in(cx, |a, _, cx| {
        a.data.new_chat(String::new(), String::new());
        a.platform
            .locations
            .remember(a.profile.as_ref().unwrap(), &a.data, Some(site));
        a.go(View::Workspace);
        a.put("address", "edited");
        a.focus_field("address");
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.view, View::Workspace);
        assert_eq!(a.get("address"), site);
        assert_eq!(a.editor.range(), 0..site.len());
        assert!(!a.platform.browsing);
        a.put("address", " ");
        a.focus_field("prompt");
        assert_eq!(a.get("address"), site);
        let task = "https://example.org/assistance";
        a.panel.assistance.insert(
            a.data.current.clone(),
            crate::browser::Help {
                saves: false,
                url: task.into(),
                answer: std::sync::mpsc::channel().0,
            },
        );
        assert_eq!(a.displayed_address(), task);
        a.data.new_chat(String::new(), String::new());
        assert_eq!(a.displayed_address(), "");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn workspace_task_switches_preserve_selection_and_close_only_the_active_page(
    cx: &mut TestAppContext,
) {
    use crate::View;
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.new_chat(String::new(), String::new());
        let owner = a.data.current.clone();
        let site = "https://example.org/library";
        a.platform
            .locations
            .remember(a.profile.as_ref().unwrap(), &a.data, Some(site));
        let page = id();
        a.data.pages.push(Page {
            id: page.clone(),
            owner: owner.clone(),
            title: "Guide".into(),
            html: "<p>Guide</p>".into(),
            ..Default::default()
        });
        a.dispatch(SelectPage(page.clone()), cx);
        assert_eq!(a.view, View::Page);
        a.dispatch(Choose("workspace_page".into(), "web".into()), cx);
        a.dispatch(Go(View::Files), cx);
        a.dispatch(WebMode, cx);
        assert_eq!(a.view, View::Workspace);
        assert_eq!(a.get("address"), site);
        a.dispatch(New(String::new()), cx);
        assert_eq!(a.get("address"), "");
        a.dispatch(Select(owner.clone()), cx);
        assert_eq!(a.get("address"), site);
        a.dispatch(ClosePage, cx);
        assert_eq!(a.view, View::Page);
        assert_eq!(a.page, page);
        assert!(a.platform.locations.get(&a.data).is_none());
        let c = a.data.chats.iter_mut().find(|c| c.id == owner).unwrap();
        for n in 0..2 {
            let event = json!({
                "action":{"tool":"open_page"},
                "result":{"url":format!("https://example.org/{n}"),"text":"Sample"}
            });
            assert!(c.track_source(&event));
            c.events.push(event);
        }
        a.dispatch(Choose("workspace_page".into(), "reader".into()), cx);
        a.dispatch(SourcePage(0), cx);
        a.dispatch(Go(View::Files), cx);
        a.dispatch(WebMode, cx);
        assert_eq!(a.source_index(), Some(0));
        a.dispatch(ClosePage, cx);
        assert_eq!(a.view, View::Page);
        assert_eq!(a.page, page);
        assert_eq!(a.data.chat().unwrap().events.len(), 2);
        a.dispatch(ClosePage, cx);
        assert_eq!(a.view, View::Workspace);
        assert_eq!(a.data.pages.len(), 1);
    });
}

#[cfg(feature = "snapshots")]
fn pending_turn() -> crate::Pending {
    crate::Pending::fixture(1700000002, false)
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn busy_agent_menu_skips_run_and_keeps_edit_available(cx: &mut TestAppContext) {
    use crate::panels::{Operation::Dropdown, op};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.tab = Tab::Agents;
        a.data.agents.push(
            Agent {
                id: "first".into(),
                name: "Review".into(),
                ..Default::default()
            }
            .into(),
        );
        a.data.new_chat(String::new(), "first".into());
        a.jobs.insert(a.data.current.clone(), pending_turn());
        a.dispatch(op(Dropdown("agent/first".into())), cx);
        assert_eq!(a.panel.row_choice, 1);
        assert!(a.row_menu_key("up", false, cx));
        assert_eq!(a.panel.row_choice, 2);
        assert!(a.row_menu_key("down", false, cx));
        assert_eq!(a.panel.row_choice, 1);
        assert!(a.row_menu_key("enter", false, cx));
        assert!(a.modal == Some(Modal::Agent));
        assert_eq!(a.jobs.len(), 1);
        a.jobs.clear();
    });
}

#[test]
fn source_reader_extracts_page_title_but_never_executes_supplied_markup() {
    let (blocks, _, title) = document::with_title(
        "<html><head><title>Archive &amp; maps</title><style>hidden</style></head><body><p>Book</p><script>omitted()</script></body></html>",
    );
    assert_eq!(title, "Archive & maps");
    assert_eq!(blocks, vec![("p".to_owned(), "Book".to_owned())]);
    let mut c = Chat::default();
    for e in [
        json!({"action":{"tool":"open_page"},"result":{"text":"a","url":"file:///tmp/doc"}}),
        json!({"action":{"tool":"open_page"},"error":"Blocked","result":{"text":"a","url":"https://example.org"}}),
        json!({"action":{"tool":"read_sources"},"result":{"text":"a","url":"https://example.org"}}),
    ] {
        assert!(!c.track_source(&e));
    }
    assert!(c.sources_open.is_empty());
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn open_page_results_follow_the_right_chat_and_preserve_user_navigation(cx: &mut TestAppContext) {
    use crate::View;
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx,|a,_,cx|{
        a.data.new_chat(String::new(),String::new());
        let owner=a.data.current.clone();
        a.jobs.insert(owner.clone(),pending_turn());
        let receive=|a:&mut Desktop,n:u32|{
            a.receive(&owner,Event::Tool(json!({"action":{"tool":"open_page"},"result":{"title":"Sample","url":format!("https://example.org/{n}"),"text":format!("Reading {n}")}}),None))
        };
        receive(a,1);
        assert_eq!(a.view,View::Workspace);
        assert_eq!(a.source_index(),Some(0));
        receive(a,2);
        assert_eq!(a.source_index(),Some(1));
        a.dispatch(SourcePage(0),cx);
        assert_eq!(a.source_index(),Some(0));
        a.dispatch(SourcePage(1),cx);
        assert_eq!(a.source_index(),Some(1));
        a.dispatch(ToggleWorkspace,cx);
        receive(a,3);
        assert_eq!(a.view,View::Chat);
        a.dispatch(New(String::new()),cx);
        let second=a.data.current.clone();
        receive(a,4);
        assert_eq!(a.data.current,second);
        assert!(a.source_index().is_none());
        a.dispatch(Select(owner.clone()),cx);
        a.dispatch(ToggleWorkspace,cx);
        assert_eq!(a.source_index(),Some(3));
        let mut restored:Store=serde_json::from_slice(&serde_json::to_vec(&a.data).unwrap()).unwrap();
        assert_eq!(restored.chat().unwrap().source_at(3).unwrap()["text"],"Reading 4");
        restored.chats.iter_mut().find(|c|c.id==owner).unwrap().move_to("moved");
        assert!(restored.chat().unwrap().source_at(3).is_none());
        a.dispatch(ClosePage,cx);
        assert!(a.source_index().is_none());
        assert!(a.data.chat().unwrap().sources_open.is_empty());
        assert_eq!(a.data.chat().unwrap().events.len(),4);
        a.jobs.clear();
        a.dispatch(Select(second),cx);
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn back_returns_to_previous_area_without_recreating_credentials(cx: &mut TestAppContext) {
    use crate::View::*;
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |a, _, cx| {
        a.data.projects.push(Project {
            id: "p".into(),
            name: "Test".into(),
            ..Default::default()
        });
        a.data.project = "p".into();
        a.go(Model);
        assert_eq!(a.back_label(), "Chat");
        a.go(Network);
        a.dispatch(Close, cx);
        assert_eq!(a.view, Chat);
        a.go(Settings);
        a.go(Connections);
        a.open_mail_settings("Gmail", "").unwrap();
        a.put("client_secret", "sample");
        a.go(Model);
        assert_eq!(a.back_label(), "Gmail");
        a.dispatch(Close, cx);
        assert!(a.mail_detail());
        assert_eq!(a.get("client_secret"), "");
        assert_eq!(a.back_label(), "Connectors");
        a.dispatch(Close, cx);
        assert_eq!(a.get("project_account"), "p");
        a.dispatch(Close, cx);
        assert_eq!(a.view, Settings);
        a.go(Tools);
        a.go(Model);
        a.dispatch(Close, cx);
        assert_eq!(a.view, Tools);
        a.dispatch(Close, cx);
        assert_eq!(a.view, Settings);
        a.dispatch(Close, cx);
        assert_eq!(a.view, Chat);
        a.go(Workspace);
        a.go(Model);
        a.data.current = "another".into();
        a.dispatch(Close, cx);
        assert_eq!(a.view, Chat);
        assert!(a.trail.is_empty());
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn search_submits_the_new_query_and_retains_the_prior_passage_on_error(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation};
    let (a, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    a.update_in(cx, |app, _, cx| {
        let agent = Agent {
            name: "Index".into(),
            kind: "Research".into(),
            ..Default::default()
        };
        let owner = agent.id.clone();
        app.data.agents.push(agent.into());
        app.data.new_chat(String::new(), owner.clone());
        app.operation(Operation::Show(Layer::Library, owner.clone()), cx)
            .unwrap();
        let first = app.panel.evidence_cache.pending.clone().unwrap();
        app.put("ext_doc", "entry");
        app.put("ext_passage", "12000");
        app.put("ext_query", "🎨".repeat(151));
        assert!(app.operation(Operation::SearchLibrary, cx).is_err());
        assert_eq!(app.get("ext_doc"), "entry");
        assert_eq!(app.get("ext_passage"), "12000");
        app.put("ext_query", " Find ");
        app.operation(Operation::SearchLibrary, cx).unwrap();
        assert_eq!(app.get("ext_filter"), "find");
        assert_eq!(app.get("ext_doc"), "");
        assert_eq!(app.get("ext_passage"), "0");
        assert_eq!(app.get("ext_results"), "0");
        let second = app.panel.evidence_cache.pending.clone().unwrap();
        assert!(!app.finish_evidence(&owner, &first, Default::default()));
        assert!(!app.finish_evidence("elsewhere", &second, Default::default()));
        assert_eq!(app.panel.evidence_cache.pending.as_ref(), Some(&second));
    });
    cx.run_until_parked();
    a.update_in(cx, |app, _, cx| {
        assert!(app.panel.evidence_cache.pending.is_none());
        app.operation(Operation::SearchLibrary, cx).unwrap();
        let last = app.panel.evidence_cache.pending.clone().unwrap();
        app.dispatch(Close, cx);
        assert!(!app.finish_evidence(&app.panel.key.clone(), &last, Default::default()));
        assert!(app.panel.evidence_cache.pending.is_none());
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn inspect_only_opens_workspace_pages_saved_for_the_run(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.new_chat(String::new(), "one".into());
        let run = a.data.current.clone();
        a.data.chats[0].events = vec![
            json!({"scope":"agent","agent":"one","request":{}}),
            json!({"action":{"tool":"save_page"},"workspacePage":"first"}),
            json!({"action":{"tool":"save_page"},"workspacePage":"first"}),
            json!({"action":{"tool":"save_page"},"workspacePage":"second"}),
            json!({"action":{"tool":"save_page"},"workspacePage":"third"}),
            json!({"scope":"legacy","request":{}}),
            json!({"action":{"tool":"save_page"},"workspacePage":"fourth"}),
        ];
        for (id, owner) in [
            ("first", "one"),
            ("second", "one"),
            ("third", "two"),
            ("fourth", "one"),
        ] {
            a.data.pages.push(Page {
                id: id.into(),
                owner: owner.into(),
                html: "<p>Review</p>".into(),
                title: id.into(),
                private_tree: true,
                assets: String::new(),
            });
        }
        assert_eq!(
            crate::run_details::pages(&a.data.chats[0], &a.data.pages).len(),
            2
        );
        a.data.new_chat(String::new(), String::new());
        let before = a.data.current.clone();
        a.data
            .chats
            .iter_mut()
            .find(|c| c.id == run)
            .unwrap()
            .preview_page = "fourth".to_owned();
        a.jobs.insert(run.clone(), pending_turn());
        assert!(a.action(Summary(run.clone()), cx).is_err());
        assert!(a.action(RunPage(run.clone(), "first".into()), cx).is_err());
        assert_eq!(a.data.current, before);
        a.jobs.remove(&run);
        for id in ["third", "fourth", "unknown"] {
            assert!(a.action(RunPage(run.clone(), id.into()), cx).is_err());
            assert_eq!(a.data.current, before);
        }
        a.action(RunPage(run.clone(), "first".into()), cx).unwrap();
        assert_eq!(a.data.current, run);
        assert_eq!(a.view, crate::View::Page);
        assert_eq!(a.page, "first");
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        let run = a.data.current.clone();
        let address = a.scoped_page("first").unwrap().preview_address();
        assert_eq!(a.get("preview_address"), address);
        assert!(a.fields.borrow().iter().any(|k| k == "preview_address"));
        assert!(
            a.commit_input("preview_address", "https://example.org".into())
                .is_err()
        );
        assert_eq!(a.get("preview_address"), address);
        assert!(!serde_json::to_string(&a.data).unwrap().contains(&address));
        a.data
            .chats
            .iter_mut()
            .find(|c| c.id == run)
            .unwrap()
            .archived = true;
        assert!(a.action(RunPage(run, "second".into()), cx).is_err());
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn editor_accepts_one_mib_without_expanding_model_access(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let text = "🔍".repeat(engine::EDITOR_LIMIT / 4);
    let path = root.join("report.txt");
    fs::write(&path, &text).unwrap();
    fs::write(root.join("binary"), b"data\0text").unwrap();
    let mut grant = Connection {
        id: "files".into(),
        folder: root.to_str().unwrap().into(),
        writable: true,
        readable: vec!["report.txt".into()],
        ..Default::default()
    };
    assert_eq!(grant.read_editor("report.txt").unwrap(), text);
    assert!(grant.read("report.txt").is_err());
    assert!(grant.read_editor("binary").is_err());
    grant.readable.clear();
    assert!(grant.read_editor("binary").is_err());
    cx.add_window(Desktop::new)
        .update(cx, |app, _, cx| {
            app.data.connections.push(grant);
            app.action(Browse("files".into(), String::new()), cx)
                .unwrap();
            app.action(Edit("files".into(), "report.txt".into()), cx)
                .unwrap();
            assert_eq!(app.get("source"), text);
            app.put("source", format!("{text}x"));
            assert!(app.action(Write, cx).is_err());
            assert_eq!(fs::read_to_string(&path).unwrap(), text);
            app.put("source", "updated");
            app.action(Write, cx).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), "updated");
            app.open_one(&path).unwrap();
            app.put("source", text.clone());
            app.action(Write, cx).unwrap();
            assert_eq!(app.selected_file().unwrap(), path);
            fs::write(&path, format!("{text}x")).unwrap();
            assert!(app.open_one(&path).is_err());
            assert!(app.action(Write, cx).is_err());
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn skip_navigation_stays_outside_modal_focus(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update(cx, |app, cx| {
        app.editor = Default::default();
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    cx.update(|_, cx| assert_eq!(app.read(cx).editor.key, "#skip"));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let a = app.read(cx);
        assert_eq!(a.editor.key, a.fields.borrow()[a.panel.content_start]);
        assert!(a.panel.content_start > 1);
    });
    app.update(cx, |a, cx| {
        a.dispatch(Open(Modal::Agent, String::new()), cx);
    });
    cx.run_until_parked();
    cx.update(|_, cx| assert!(!app.read(cx).fields.borrow().iter().any(|k| k == "#skip")));
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn share_review_rechecks_the_active_task_and_grants(cx: &mut TestAppContext) {
    use crate::browser::{Help, Reply, Reviewed};
    cx.add_window(Desktop::new).update(cx,|a,_,cx|{
 a.data.projects.push(Project{id:"public".into(),tools:vec!["research_browser".into(),"research_plan".into()],..Default::default()});
 a.data.new_chat("public".into(),String::new());
 let id=a.data.current.clone();
 let url="https://example.org/index".to_string();
 let (answer,rx)=std::sync::mpsc::channel();
 a.panel.assistance.insert(id.clone(),Help{url:url.clone(),answer,saves:true});
 a.go(crate::View::Workspace);
 let link=|path:&str|crate::browser::ReviewedLink{href:format!("https://example.org/{path}"),label:path.to_string(),selected:false};
 a.platform.reviewed=Some(Reviewed{url,text:"Public records".into(),links:vec![link("one"),link("two")]});
 assert!(a.action(ShareSource,cx).is_err());
 assert!(a.action(Toggle("review_link/0".into()),cx).is_err());
 a.platform.review_owner=id.clone();
 assert!(a.action(Toggle("review_link/3".into()),cx).is_err());
 a.action(Toggle("review_link/1".into()),cx).unwrap();
 assert!(a.action(ShareSource,cx).is_err());
 a.jobs.insert(id,pending_turn());
 a.data.projects[0].tools.pop();
 assert!(a.action(ShareSource,cx).is_err());
 assert!(rx.try_recv().is_err());
 a.data.projects[0].tools.push("research_plan".into());
 a.action(ShareSource,cx).unwrap();
 assert!(matches!(rx.try_recv().unwrap().unwrap(),Reply::Page(page) if page.text=="Public records"&&page.links.len()==1&&page.links[0].label=="two"));
 assert!(a.platform.reviewed.is_none()&&a.panel.assistance.is_empty());
 }).unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn unavailable_network_keeps_saved_choice_and_dialog_contains_no_form_secrets(
    cx: &mut TestAppContext,
) {
    cx.add_window(Desktop::new)
        .update(cx, |a, _, cx| {
            a.go(crate::View::Network);
            a.data.network_enabled = true;
            a.start_network();
            assert!(
                a.data.network_enabled && a.share.is_none() && !a.panel.network_error.is_empty()
            );
            a.dispatch(StopNetwork, cx);
            assert!(!a.data.network_enabled && a.panel.network_error.is_empty());
            let mut test = crate::sharing::fixture(&a.data);
            test.password = "Session only".into();
            a.share = Some(test);
            a.dispatch(
                crate::panels::show(crate::panels::Layer::NetworkLogin, ""),
                cx,
            );
            assert_eq!(a.panel.overlay, Some(crate::panels::Layer::NetworkLogin));
            assert!(!a.form.values().any(|v| v == "Session only"));
            a.dispatch(Close, cx);
            assert!(a.panel.overlay.is_none());
            assert!(
                !serde_json::to_string(&a.data)
                    .unwrap()
                    .contains("Session only")
            );
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn terminal_stays_at_chat_root_and_opening_an_external_file_never_grants_run(
    cx: &mut TestAppContext,
) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        a.data = Store::default();
        a.data.new_chat(String::new(), String::new());
        let owner = a.data.current.clone();
        a.go(crate::View::Files);
        let root = a.terminal_dir().unwrap();
        fs::create_dir(root.join("src")).unwrap();
        let inside = root.join("src/example.py");
        fs::write(&inside, "# private").unwrap();
        let terminal = crate::terminal::sample();
        let session = terminal.id.clone();
        a.terminal = Some(terminal);
        a.open_one(&inside).unwrap();
        assert_eq!(a.file_target(true).unwrap(), inside);
        assert_eq!(a.terminal_dir().unwrap(), root);
        let outside = root.parent().unwrap().join("other.py");
        fs::write(&outside, "# outside").unwrap();
        a.open_one(&outside).unwrap();
        assert_eq!(a.terminal_dir().unwrap(), root);
        assert_eq!(a.file_target(false).unwrap(), outside);
        assert!(a.file_target(true).is_err());
        assert_eq!(a.terminal.as_ref().unwrap().id, session);
        a.data.new_chat(String::new(), String::new());
        a.go(crate::View::Files);
        assert_ne!(a.terminal_dir().unwrap(), root);
        assert!(a.terminal.is_none());
        a.data.current = owner;
        a.go(crate::View::Files);
        assert_eq!(a.terminal.as_ref().unwrap().id, session);
        assert!(a.file_target(true).is_err());
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn script_names_allocate_stable_ids_without_reusing_grants(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation::Commit, op, show};
    cx.add_window(Desktop::new)
        .update(cx, |a, _, cx| {
            a.data = Store::default();
            a.data.projects.push(Project {
                id: "first".into(),
                tools: vec!["koala-cafe-script".into()],
                ..Default::default()
            });
            a.data.ext.catalog.push(crate::Definition {
                id: "koala-cafe-script-2".into(),
                archived: true,
                ..Default::default()
            });
            assert_eq!(
                a.data.new_tool_id("Search sites"),
                "koala-search-sites-2"
            );
            a.dispatch(show(Layer::Script, ""), cx);
            a.put("ext_name", "Café — script");
            a.put("ext_description", "Cat");
            let command = std::env::current_exe().unwrap();
            let dir = command.parent().unwrap();
            a.put("ext_command", format!("  {}  ", command.display()));
            a.put("ext_directory", format!(" {} ", dir.display()));
            a.put("ext_arguments", "a b\r\n\r\n  c  \r\n");
            a.dispatch(op(Commit), cx);
            let key = "koala-cafe-script-3";
            assert_eq!(a.data.ext.catalog.last().unwrap().id, key, "{}", a.error);
            a.dispatch(show(Layer::Script, key), cx);
            a.put("ext_name", "Other");
            a.dispatch(op(Commit), cx);
            let tool = a.data.ext.catalog.last().unwrap();
            assert_eq!((tool.id.as_str(), tool.name.as_str()), (key, "Other"));
            assert_eq!(tool.command, command.to_string_lossy());
            assert_eq!(tool.directory, dir.to_string_lossy());
            assert_eq!(tool.arguments, ["a b", "", "  c  ", ""]);
            assert!(!tool.enabled);
            let saved = vec!["embedded\nnewline".to_string(), String::new()];
            a.data.ext.catalog.last_mut().unwrap().arguments = saved.clone();
            a.dispatch(show(Layer::Script, key), cx);
            a.put("ext_name", "Renamed");
            a.dispatch(op(Commit), cx);
            assert_eq!(a.data.ext.catalog.last().unwrap().arguments, saved);
            assert_eq!(a.data.projects[0].tools, ["koala-cafe-script"]);
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn code_program_has_a_disabled_independent_copy_with_literal_argument_handling(
    cx: &mut TestAppContext,
) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx,|a,_,_|{
        a.data=Store::default();
        a.data.new_chat(String::new(),String::new());
        let owner=a.data.current.clone();
        a.jobs.insert(owner.clone(),pending_turn());
        let result=json!({"action":{"tool":"code","language":"Python","instructions":"Echo the argument list."},"result":{"program":{"name":"Echo","description":"Print a JSON list of inputs","language":"Python","filename":"main.py","source":"import json,sys\nprint(json.dumps(sys.argv[1:]))"}}});
        a.receive(&owner,Event::Tool(result,None));
        let e=&a.data.chats[0].events[0];
        assert_eq!(e["result"]["toolId"],"koala-echo","{}",a.error);
        let def=&a.data.ext.catalog[0];
        assert!(!def.enabled);
        assert!(!a.data.available(&def.id));
        let chat_file=a.profile.as_ref().unwrap().program_file(&owner,e).unwrap();
        fs::write(&chat_file,"raise SystemExit(1)").unwrap();
        assert_ne!(chat_file,std::path::PathBuf::from(&def.arguments[2]));
        assert!(crate::services::script(def,"[]").is_err());
        let mut granted=def.clone();
        granted.enabled=true;
        let args=json!(["two words","$(placeholder)","--option","'","line\nbreak"]);
        let response=crate::services::script(&granted,&args.to_string()).unwrap();
        assert_eq!(response["status"],0,"{response}");
        assert_eq!(serde_json::from_str::<serde_json::Value>(response["output"].as_str().unwrap()).unwrap(),args);
        let mut html=e.clone();
        html["result"]["program"]["language"]=json!("HTML");
        html["result"]["program"]["filename"]=json!("index.html");
        assert!(a.profile.as_ref().unwrap().cli_definition("ignored".into(),&html).is_err());
        let mut invalid=e.clone();
        invalid["result"]["program"]["filename"]=json!("../main.py");
        assert!(a.profile.as_ref().unwrap().cli_definition("ignored".into(),&invalid).is_err());
        let mut late=e.clone();
        late["result"]["program"]["name"]=json!("Late");
        a.jobs.get_mut(&owner).unwrap().stop.store(true,std::sync::atomic::Ordering::Release);
        a.receive(&owner,Event::Tool(late,None));
        assert_eq!(a.data.ext.catalog.len(),1);
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn new_builder_page_belongs_to_the_overview_and_requires_a_current_grant(cx: &mut TestAppContext) {
    use crate::panels::{Operation::*, op};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.data.agents.push(
            Agent {
                id: "builder".into(),
                name: "Builder".into(),
                tools: vec![],
                ..Default::default()
            }
            .into(),
        );
        a.dispatch(op(AgentPage("builder".into())), cx);
        a.dispatch(ToggleWorkspace, cx);
        let new_page = || Open(Modal::Page, String::new());
        assert!(a.action(new_page(), cx).is_err());
        a.data.agents[0].settings.tools.push("save_page".into());
        a.data.agents[0].settings.policy.private_tree = true;
        assert!(a.action(new_page(), cx).is_err());
        a.data.agents[0].settings.policy.private_tree = false;
        a.action(new_page(), cx).unwrap();
        a.put("name", "Guide");
        a.put("html", "<main>Guide</main>");
        a.data.agents[0].settings.tools.clear();
        assert!(a.action(Save, cx).is_err());
        assert!(a.data.pages.is_empty());
        a.data.agents[0].settings.tools.push("save_page".into());
        a.action(Save, cx).unwrap();
        assert_eq!(a.scoped_page(&a.page).unwrap().owner, "builder");
        assert!(a.data.chats.is_empty());
        a.data.new_chat("other".into(), String::new());
        assert!(a.scoped_page(&a.page).is_none());
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn agent_workspace_keeps_the_overview_without_borrowing_a_chat(cx: &mut TestAppContext) {
    use crate::{
        Page, View,
        panels::{Operation::*, op},
    };
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        for id in ["first", "other"] {
            a.data.agents.push(
                Agent {
                    id: id.into(),
                    name: id.into(),
                    ..Default::default()
                }
                .into(),
            );
            a.data.pages.push(Page {
                id: format!("{id}-page"),
                owner: id.into(),
                ..Default::default()
            });
        }
        a.data.new_chat("project".into(), String::new());
        let count = a.data.chats.len();
        a.dispatch(op(AgentPage("first".into())), cx);
        a.dispatch(ToggleWorkspace, cx);
        assert!(a.showing_agents());
        assert_eq!(a.data.overview_agent(), Some("first"));
        assert_eq!(a.back_label(), "All agents");
        a.operation(AgentDetails("first".into()), cx).unwrap();
        assert!(a.action(Send, cx).is_err());
        assert!(a.action(SelectPage("other-page".into()), cx).is_err());
        a.action(
            Choose("workspace_page".into(), "page/first-page".into()),
            cx,
        )
        .unwrap();
        assert_eq!(a.view, View::Page);
        assert_eq!(a.owner(), "first");
        a.dispatch(ClosePage, cx);
        assert_eq!(a.view, View::Workspace);
        assert!(!a.panel.closed_previews.contains(""));
        let site = "https://example.org/library";
        a.platform
            .locations
            .remember(a.profile.as_ref().unwrap(), &a.data, Some(site));
        a.platform
            .locations
            .prune(a.profile.as_ref().unwrap(), &a.data);
        a.dispatch(ToggleWorkspace, cx);
        assert_eq!(a.view, View::Agents);
        a.dispatch(ToggleWorkspace, cx);
        assert_eq!(a.get("address"), site);
        a.dispatch(Close, cx);
        assert_eq!(a.view, View::Agents);
        assert!(a.panel.agent_page.is_empty());
        a.dispatch(ToggleWorkspace, cx);
        assert!(a.action(SelectPage("first-page".into()), cx).is_err());
        a.dispatch(op(AgentPage("other".into())), cx);
        a.dispatch(ToggleWorkspace, cx);
        assert_eq!(a.get("address"), "");
        assert_eq!(a.data.chats.len(), count);
        assert!(a.data.current.is_empty() && a.data.project.is_empty());
        assert!(a.platform.locations.get(&a.data).is_none());
        a.data.new_chat(String::new(), "first".into());
        let run = a.data.current.clone();
        a.data.chats[0].preview_page = "other-page".into();
        a.dispatch(op(AgentPage("first".into())), cx);
        assert_eq!(a.view, View::Workspace);
        assert_eq!(a.get("address"), site);
        a.dispatch(ClosePage, cx);
        assert!(a.platform.locations.get(&a.data).is_none());
        a.dispatch(Close, cx);
        a.dispatch(op(AgentPage("first".into())), cx);
        assert_eq!(a.view, View::Agents);
        a.jobs.insert(run.clone(), pending_turn());
        a.receive(
            &run,
            Event::Tool(
                json!({"action":{"tool":"save_page"}}),
                Some(Page {
                    id: "result".into(),
                    owner: "first".into(),
                    title: "Overview".into(),
                    html: "<h1>Ready</h1>".into(),
                    ..Default::default()
                }),
            ),
        );
        assert_eq!(a.view, View::Page);
        assert_eq!(a.page, "result");
        a.dispatch(ToggleWorkspace, cx);
        a.dispatch(op(AgentPage("other".into())), cx);
        a.dispatch(op(AgentPage("first".into())), cx);
        assert_eq!(a.view, View::Agents);
        a.dispatch(ToggleWorkspace, cx);
        assert_eq!(a.view, View::Page);
        assert_eq!(a.page, "result");
        a.jobs.clear();
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn agent_pages_keep_run_controls_and_history_with_their_owner(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation::*, op};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        for key in ["first", "second"] {
            a.data.agents.push(
                Agent {
                    id: key.into(),
                    name: key.into(),
                    ..Default::default()
                }
                .into(),
            );
            a.data.new_chat(String::new(), key.into());
            a.jobs.insert(a.data.current.clone(), pending_turn());
        }
        let first = a.data.chats[1].id.clone();
        let second = a.data.chats[0].id.clone();
        a.dispatch(Nav(Tab::Agents), cx);
        a.dispatch(op(AgentPage("first".into())), cx);
        assert!(a.data.current.is_empty() && a.data.project.is_empty());
        assert_eq!(a.back_label(), "All agents");
        assert!(
            a.operation(AgentPause("first".into(), second.clone()), cx)
                .is_err()
        );
        a.operation(AgentPause("first".into(), first.clone()), cx)
            .unwrap();
        assert!(
            a.jobs[&first]
                .paused
                .load(std::sync::atomic::Ordering::Acquire)
        );
        assert!(
            !a.jobs[&second]
                .paused
                .load(std::sync::atomic::Ordering::Acquire)
        );
        a.jobs.clear();
        a.operation(AgentDetails("first".into()), cx).unwrap();
        a.operation(AgentHistory("first".into()), cx).unwrap();
        assert_eq!(a.panel.history_limit["first"], 48);
        a.operation(Show(Layer::Flow, first.clone()), cx).unwrap();
        assert_eq!(a.panel.key, first);
        a.dispatch(Close, cx);
        assert!(a.operation(Transcript("first".into(), second), cx).is_err());
        a.operation(Transcript("first".into(), first), cx).unwrap();
        assert_eq!(a.back_label(), "Agent");
        a.dispatch(Close, cx);
        assert!(a.view == crate::View::Agents);
        assert_eq!(a.panel.agent_page, "first");
        a.dispatch(Close, cx);
        assert!(a.panel.agent_page.is_empty());
        a.dispatch(op(AgentPage("second".into())), cx);
        assert!(!a.panel.history_limit.contains_key("second"));
        assert!(!a.panel.expanded_agents.contains("second"));
        assert!(a.operation(AgentHistory("first".into()), cx).is_err());
        a.dispatch(Nav(Tab::Agents), cx);
        assert!(a.panel.agent_page.is_empty());
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn sidebar_windows_skip_archives_separate_owners_and_move_focus(cx: &mut TestAppContext) {
    use crate::panels::Operation::MoreEntries;
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.chats.clear();
        for n in 0..18 {
            for runs in [false, true] {
                let owner = "reports".to_owned();
                a.data.chats.push(Chat {
                    id: format!("{runs}-{n}"),
                    updated: n,
                    archived: n == 9,
                    agent: if runs { owner.clone() } else { String::new() },
                    project: owner,
                    ..Default::default()
                });
            }
        }
        assert_eq!(a.nav_entries(true, "reports").len(), 17);
        assert_eq!(a.nav_entries(false, "reports").len(), 17);
        let owner = "reports".to_owned();
        a.operation(MoreEntries(true, owner.clone()), cx).unwrap();
        assert_eq!(a.editor.key, "#chat/true-12");
        assert_eq!(a.panel.nav_limits[&(true, owner.clone())], 15);
        assert!(!a.panel.nav_limits.contains_key(&(false, owner.clone())));
        a.operation(MoreEntries(false, owner.clone()), cx).unwrap();
        assert_eq!(a.editor.key, "#chat/false-5");
        a.operation(MoreEntries(true, owner.clone()), cx).unwrap();
        assert_eq!(a.editor.key, "#chat/true-1");
        a.operation(MoreEntries(true, owner.clone()), cx).unwrap();
        assert_eq!(a.panel.nav_limits[&(true, owner)], 25);
    });
}

#[cfg(all(feature = "snapshots", target_os = "macos"))]
#[gpui::test]
fn dock_reopen_keeps_one_window_and_releases_previous_work(cx: &mut TestAppContext) {
    use crate::{View, present_desktop};
    cx.update(|app| present_desktop(app, None));
    cx.run_until_parked();
    let window = cx.update(|app| {
        assert_eq!(app.windows().len(), 1);
        present_desktop(app, None);
        assert_eq!(app.windows().len(), 1);
        app.windows()[0]
    });
    let (flag, sign_in, old, dir) = window
        .read(cx, |desktop: gpui::Entity<Desktop>, _| desktop)
        .unwrap()
        .update(cx, |desktop, cx| {
            let job = pending_turn();
            let flag = job.stop.clone();
            desktop.jobs.insert("test".into(), job);
            let auth = Cancel::default();
            desktop.panel.sign_in = Some(auth.clone());
            (
                flag,
                auth,
                cx.weak_entity(),
                desktop.profile.as_ref().unwrap().dir.clone(),
            )
        });
    window.update(cx, |_, w, _| w.remove_window()).unwrap();
    cx.run_until_parked();
    assert!(cx.update(|app| app.windows().is_empty()));
    if let Some(old) = old.upgrade() {
        old.update(cx, |desktop, _| {
            assert!(
                desktop.blocked
                    && desktop.profile.is_none()
                    && desktop.share.is_none()
                    && desktop.jobs.is_empty()
            )
        });
    }
    let reopened = Profile::open(dir).unwrap();
    drop(reopened);
    assert!(flag.load(std::sync::atomic::Ordering::Acquire));
    assert!(sign_in.load(std::sync::atomic::Ordering::Acquire));
    cx.update(|app| present_desktop(app, Some(Go(View::Settings))));
    cx.run_until_parked();
    let new = cx.update(|app| app.windows()[0]);
    assert_eq!(
        new.read(cx, |desktop: gpui::Entity<Desktop>, app| desktop
            .read(app)
            .view)
            .unwrap(),
        View::Settings
    );
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn agent_overview_routes_browser_help_to_its_own_live_run(cx: &mut TestAppContext) {
    use crate::{
        View,
        engine::Event,
        panels::{Operation::AgentPage, op},
    };
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        for id in ["a", "b"] {
            a.data.agents.push(
                Agent {
                    id: id.into(),
                    name: id.into(),
                    ..Default::default()
                }
                .into(),
            );
        }
        a.data.new_chat(String::new(), "a".into());
        let run = a.data.current.clone();
        a.data.pages.push(Page {
            id: "preview".into(),
            owner: "a".into(),
            ..Default::default()
        });
        a.data.chats[0].preview_page = "preview".into();
        a.jobs.insert(run.clone(), pending_turn());
        a.dispatch(op(AgentPage("b".into())), cx);
        let (answer, rx) = std::sync::mpsc::channel();
        let url = "https://example.org/task";
        a.receive(
            &run,
            Event::BrowserHelp(crate::browser::Help {
                saves: false,
                answer,
                url: url.into(),
            }),
        );
        assert!(a.workspace_assistance().is_none());
        a.dispatch(op(AgentPage("a".into())), cx);
        assert_eq!(a.view, View::Agents);
        assert_eq!(a.workspace_assistance().unwrap().0, run);
        a.data.chats[0].archived = true;
        assert!(a.workspace_assistance().is_none());
        a.data.chats[0].archived = false;
        let job = a.jobs.remove(&run).unwrap();
        assert!(a.workspace_assistance().is_none());
        a.jobs.insert(run.clone(), job);
        a.action(ToggleWorkspace, cx).unwrap();
        assert_eq!(a.data.current, run);
        assert_eq!(a.view, View::Workspace);
        assert_eq!(a.get("address"), url);
        assert!(rx.try_recv().is_err());
        a.action(ResumeBrowser(false), cx).unwrap();
        assert!(rx.try_recv().unwrap().is_err());
        a.jobs.clear();
        a.dispatch(op(AgentPage("a".into())), cx);
        assert_eq!(a.view, View::Page);
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn workspace_selection_keeps_modes_and_manual_locations_scoped(cx: &mut TestAppContext) {
    use crate::{
        View,
        panels::{Operation::AgentPage, op},
    };
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        for (id, code) in [("one", false), ("two", false), ("three", true)] {
            a.data.projects.push(Project {
                id: id.into(),
                name: id.into(),
                code,
                ..Default::default()
            });
        }
        a.dispatch(New("one".into()), cx);
        let first = a.data.current.clone();
        a.dispatch(Go(View::Files), cx);
        a.dispatch(New("two".into()), cx);
        let second = a.data.current.clone();
        assert_eq!(a.view, View::Chat);
        a.dispatch(Select(first.clone()), cx);
        assert_eq!(a.view, View::Files);
        a.dispatch(HideWorkspace, cx);
        a.dispatch(Select(first.clone()), cx);
        assert_eq!(a.view, View::Chat);
        a.dispatch(ToggleWorkspace, cx);
        assert_eq!(a.view, View::Files);
        a.data
            .chats
            .iter_mut()
            .find(|c| c.id == first)
            .unwrap()
            .move_to("two");
        a.dispatch(Select(first), cx);
        assert_eq!(a.view, View::Chat);
        a.data.new_chat("three".into(), String::new());
        let code = a.data.current.clone();
        a.dispatch(Select(code.clone()), cx);
        assert_eq!(a.view, View::Files);
        a.dispatch(WebMode, cx);
        let site = "https://example.org/code";
        a.platform
            .locations
            .remember(a.profile.as_ref().unwrap(), &a.data, Some(site));
        a.dispatch(Select(second.clone()), cx);
        a.dispatch(Select(code.clone()), cx);
        assert_eq!(a.view, View::Workspace);
        assert_eq!(a.get("address"), site);
        a.dispatch(HideWorkspace, cx);
        a.dispatch(Select(code.clone()), cx);
        assert_eq!(a.view, View::Chat);
        a.dispatch(ToggleWorkspace, cx);
        assert_eq!(a.get("address"), site);
        a.data.agents.push(
            Agent {
                id: "agent".into(),
                name: "Review".into(),
                ..Default::default()
            }
            .into(),
        );
        a.dispatch(op(AgentPage("agent".into())), cx);
        assert_eq!(a.view, View::Agents);
        let site = "https://example.org/agent";
        a.platform
            .locations
            .remember(a.profile.as_ref().unwrap(), &a.data, Some(site));
        a.dispatch(Select(second.clone()), cx);
        a.dispatch(op(AgentPage("agent".into())), cx);
        assert!(a.showing_agents());
        assert_eq!(a.view, View::Workspace);
        assert_eq!(a.get("address"), site);
        a.dispatch(Select(second), cx);
        assert_eq!(a.get("address"), "");
        a.dispatch(Select(code), cx);
        a.dispatch(Go(View::Files), cx);
        a.file = "draft.txt".into();
        a.put("source", "Keep me");
        a.dispatch(op(AgentPage("agent".into())), cx);
        assert_eq!(a.view, View::Files);
        assert_eq!(a.get("source"), "Keep me");
        assert!(a.error.contains("Save or discard"));
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn keyboard_can_reach_the_files_divider_without_a_mouse(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| a.dispatch(Nav(Tab::Code), cx));
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        let order = a.fields.borrow().clone();
        let divider = order.iter().position(|k| k == "#terminal-divider").unwrap();
        a.focus_field(&order[divider - 1]);
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("tab home down");
    cx.update(|_, cx| {
        assert_eq!(app.read(cx).editor.key, "#terminal-divider");
        assert_eq!(app.read(cx).data.terminal_percent, 78);
    });
    cx.simulate_keystrokes("tab");
    cx.update(|_, cx| assert_ne!(app.read(cx).editor.key, "#terminal-divider"));
}

#[test]
fn request_defaults_reach_both_local_protocols_and_keep_existing_choices() {
    let mut s = Store {
        model: "local".into(),
        ..Default::default()
    };
    s.new_chat(String::new(), String::new());
    let chat = s.chat().unwrap();
    let body = s.request(chat).unwrap();
    assert_eq!(s.scoped(chat).unwrap().steps, 6);
    assert_eq!(
        body["messages"][0]["content"],
        crate::model_defaults::CHAT_PROMPT
    );
    assert!(!s.system.is_empty());
    assert_eq!(body["options"]["num_ctx"], 32768);
    assert_eq!(body["think"], false);
    s.system.clear();
    s.ext.inference.tools = 111;
    let mut saved: Store = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    assert!(saved.system.is_empty());
    assert_eq!(saved.scoped(saved.chat().unwrap()).unwrap().steps, 111);
    saved.options[1] = true;
    saved.server = "http://127.0.0.1:8080/v1".into();
    let body = saved.request(saved.chat().unwrap()).unwrap();
    assert_eq!(body["chat_template_kwargs"]["enable_thinking"], true);
    assert!(body.get("think").is_none());
    assert_eq!(body["max_tokens"], 8192);
    saved.ext.inference.tokens = 2123;
    saved.ext.inference.configured = true;
    assert_eq!(
        saved.request(saved.chat().unwrap()).unwrap()["max_tokens"],
        2123
    );
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn agent_limits_use_workspace_defaults_and_round_trip_large_values_without_running(
    cx: &mut TestAppContext,
) {
    cx.add_window(Desktop::new)
        .update(cx, |a, _, cx| {
            a.dispatch(Open(Modal::Agent, String::new()), cx);
            a.put("name", "Review");
            a.put("scheduled", "false");
            assert_eq!(a.get("step_mode"), "Use workspace setting");
            assert_eq!(a.get("context_tokens"), "");
            a.put("step_mode", "Set limit");
            a.put("steps", "200");
            a.put("minutes", "600");
            a.put("context_tokens", "1023");
            a.dispatch(Save, cx);
            assert!(a.data.agents.is_empty());
            a.put("context_tokens", "4096");
            a.dispatch(TabYaml, cx);
            let document = a.get("yaml").to_owned();
            assert!(document.contains("toolCallLimit: 200"));
            assert!(document.contains("runTimeoutMinutes: 600"));
            a.dispatch(TabYaml, cx);
            assert_eq!(a.get("context_tokens"), "4096");
            a.dispatch(Save, cx);
            let s = a.profile.as_ref().unwrap().load().unwrap();
            let c = Chat {
                agent: s.agents[0].id.clone(),
                ..Default::default()
            };
            let scope = s.scoped(&c).unwrap();
            assert_eq!((scope.steps, scope.minutes), (200, 600));
            let body = s.request(&c).unwrap();
            assert_eq!(body["options"]["num_ctx"], 4096);
            assert_eq!(body["keep_alive"], "15m");
            assert!(s.chats.is_empty());
        })
        .unwrap();
}

#[test]
fn composer_uses_the_visible_project_and_never_borrows_a_different_area() {
    let mut s = Store::default();
    for (name, code, section, key) in [
        ("General", false, "older", "legacy"),
        ("Program", true, "", "code"),
        ("Studio", false, "", "studio"),
        ("GENERAL", false, "", "general"),
    ] {
        s.projects.push(Project {
            id: key.into(),
            name: name.into(),
            code,
            legacy_section: section.into(),
            memory: format!("memory-{key}"),
            folded: true,
            ..Default::default()
        });
    }
    assert_eq!(
        s.composer_project("", false).unwrap().unwrap().id,
        "general"
    );
    assert_eq!(s.composer_project("", true).unwrap().unwrap().id, "code");
    s.begin_chat("", false).unwrap();
    assert_eq!(s.project, "general");
    assert!(!s.project().unwrap().folded);
    let payload = s.request(s.chat().unwrap()).unwrap().to_string();
    assert!(payload.contains("memory-general"));
    assert!(
        !payload.contains("memory-code")
            && !payload.contains("memory-legacy")
            && !payload.contains("memory-studio")
    );
    s.begin_chat("studio", false).unwrap();
    s.chats[0].draft = "preserve".into();
    s.begin_chat("", false).unwrap();
    assert_eq!(s.project, "studio");
    assert_eq!(s.chats[1].draft, "preserve");
    let snapshot = serde_json::to_value(&s).unwrap();
    assert!(s.begin_chat("code", false).is_err());
    assert!(s.begin_chat("missing", false).is_err());
    assert_eq!(serde_json::to_value(&s).unwrap(), snapshot);
    s.projects.retain(|p| p.id != "studio");
    assert!(s.begin_chat("", false).is_err());
    s.current.clear();
    s.project.clear();
    s.begin_chat("", true).unwrap();
    assert_eq!(s.project, "code");
    assert_eq!(s.projects.len(), 3);
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn first_draft_and_new_chat_share_the_destination_without_moving_history(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.tab = Tab::Chats;
        assert!(a.tools_project().is_none() && a.data.projects.is_empty());
        a.commit_input("prompt", "First draft".into()).unwrap();
        assert!(a.data.chats.is_empty() && a.data.projects.is_empty());
        assert!(
            !serde_json::to_string(&a.data)
                .unwrap()
                .contains("First draft")
        );
        a.dispatch(Nav(Tab::Code), cx);
        assert!(a.tools_project().is_none() && a.get("prompt").is_empty());
        a.commit_input("prompt", "Code draft".into()).unwrap();
        a.dispatch(Nav(Tab::Agents), cx);
        a.dispatch(Nav(Tab::Chats), cx);
        assert_eq!(a.get("prompt"), "First draft");
        assert!(a.data.chats.is_empty() && a.data.projects.is_empty());
        a.dispatch(Send, cx);
        assert!(a.data.chats.is_empty() && a.data.projects.is_empty());
        assert_eq!(a.get("prompt"), "First draft");
        a.start_first_message().unwrap();
        let project = a.data.project.clone();
        assert_eq!(a.tools_project().unwrap().name, "General");
        assert_eq!(a.data.chats[0].draft, "First draft");
        a.dispatch(New(String::new()), cx);
        assert_eq!(a.data.project, project);
        assert!(a.get("prompt").is_empty());
        assert_eq!(a.data.chats[1].draft, "First draft");
        a.dispatch(Nav(Tab::Code), cx);
        assert_eq!(a.get("prompt"), "Code draft");
        assert!(a.tools_project().is_none() && a.data.projects.len() == 1);
        a.start_first_message().unwrap();
        assert_ne!(a.data.project, project);
        assert!(a.tools_project().unwrap().code);
        assert!(a.panel.unsent.is_empty());
        a.dispatch(Nav(Tab::Chats), cx);
        a.data.new_chat("".into(), "".into());
        let old = a.data.current.clone();
        a.dispatch(New(String::new()), cx);
        assert_eq!(a.data.project, project);
        assert!(
            a.data
                .chats
                .iter()
                .find(|c| c.id == old)
                .unwrap()
                .project
                .is_empty()
        );
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn switching_areas_restores_the_selected_draft_and_skips_removed_and_archived_rows(
    cx: &mut TestAppContext,
) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.tab = Tab::Chats;
        a.dispatch(New(String::new()), cx);
        let older = a.data.current.clone();
        a.commit_input("prompt", "older draft".into()).unwrap();
        a.dispatch(New(String::new()), cx);
        let recent = a.data.current.clone();
        a.data.chats[0].updated += 900;
        a.dispatch(Select(older.clone()), cx);
        a.dispatch(Nav(Tab::Code), cx);
        a.dispatch(New(String::new()), cx);
        let program = a.data.current.clone();
        a.commit_input("prompt", "program draft".into()).unwrap();
        a.dispatch(Nav(Tab::Agents), cx);
        a.dispatch(Nav(Tab::Chats), cx);
        assert_eq!(a.data.current, older);
        assert_eq!(a.get("prompt"), "older draft");
        a.dispatch(Nav(Tab::Code), cx);
        assert_eq!(a.data.current, program);
        assert_eq!(a.get("prompt"), "program draft");
        a.data
            .chats
            .iter_mut()
            .find(|c| c.id == older)
            .unwrap()
            .archived = true;
        a.dispatch(Nav(Tab::Chats), cx);
        assert_eq!(a.data.current, recent);
        assert!(a.get("prompt").is_empty());
        a.data.chats.retain(|c| c.id != program);
        a.dispatch(Nav(Tab::Code), cx);
        assert!(a.data.current.is_empty() && a.get("prompt").is_empty());
    })
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn options_on_empty_drafts_are_area_local_and_consumed_once(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.tab = Tab::Chats;
        a.dispatch(Toggle("option0".into()), cx);
        a.dispatch(Toggle("option1".into()), cx);
        assert_eq!(a.composer_options(), [true, true, false, false]);
        a.dispatch(Nav(Tab::Code), cx);
        assert_eq!(a.composer_options(), [false; 4]);
        a.commit_input("prompt", "program".into()).unwrap();
        a.start_first_message().unwrap();
        let code = a.data.current.clone();
        a.dispatch(Nav(Tab::Chats), cx);
        assert_eq!(a.composer_options(), [true, true, false, false]);
        a.commit_input("prompt", "draft".into()).unwrap();
        a.start_first_message().unwrap();
        assert!(a.data.scoped(a.data.chat().unwrap()).unwrap().think);
        assert_eq!(a.data.current_options(), [true, true, false, false]);
        a.dispatch(New(String::new()), cx);
        assert_eq!(a.composer_options(), [false; 4]);
        a.dispatch(Select(code), cx);
        assert_eq!(a.composer_options(), [false; 4]);
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn streaming_preserves_the_readers_position_and_resumes_at_the_end(cx: &mut TestAppContext) {
    use gpui::{point, px};
    let (app, cx) = cx.add_window_view(Desktop::new);
    let key = app.update(cx, |a, cx| {
        a.data = Store::default();
        a.tab = Tab::Chats;
        a.dispatch(New(String::new()), cx);
        let key = a.data.current.clone();
        a.data.chats[0]
            .messages
            .push(Message::new("user", "Question".into()));
        a.jobs.insert(key.clone(), pending_turn());
        a.dispatch(New(String::new()), cx);
        assert_eq!(key, a.data.current);
        for i in 0..4 {
            a.dispatch(Toggle(format!("option{i}")), cx);
        }
        assert_eq!(a.composer_options(), [false, false, true, true]);
        a.receive(&key, Event::Request(json!({"model":"local"})));
        a.receive(
            &key,
            Event::Chunk(
                "## First\n\n".to_owned() + &"Paragraph\n\n".repeat(100),
                String::new(),
            ),
        );
        cx.notify();
        key
    });
    cx.run_until_parked();
    app.update(cx, |a, cx| {
        assert!(a.history.max_offset().y > px(200.));
        assert!(a.following_reply());
        a.history.set_offset(point(px(0.), px(-75.)));
        a.receive(
            &key,
            Event::Chunk(
                "Another line\n\n".repeat(10),
                "Intermediate reasoning".into(),
            ),
        );
        assert!(!a.scroll);
        assert_eq!(a.data.chats[0].messages.len(), 1);
        cx.notify();
    });
    cx.run_until_parked();
    app.update(cx, |a, cx| {
        assert_eq!(a.history.offset().y, px(-75.));
        a.history
            .set_offset(point(px(0.), px(10.) - a.history.max_offset().y));
        a.receive(&key, Event::Chunk("Last line".into(), String::new()));
        assert!(a.scroll);
        a.receive(&key, Event::End(Ok(())));
        let c = &a.data.chats[0];
        assert_eq!(c.messages.len(), 2);
        assert_eq!(c.messages[1].time, 1700000002);
        assert_eq!(c.messages[1].reasoning, "Intermediate reasoning");
        assert!(c.messages[1].content.ends_with("Last line"));
        assert!(!a.jobs.contains_key(&key));
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|_, cx| assert!(app.read(cx).following_reply()));
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn nested_removal_traps_focus_and_enter_cancels_before_any_deletion(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update(cx, |a, cx| {
        a.data = Store::default();
        a.dispatch(New(String::new()), cx);
        a.dispatch(Open(Modal::Chat, a.data.current.clone()), cx);
        a.dispatch(Remove, cx);
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        let a = app.read(cx);
        assert_eq!(a.modal, Some(Modal::Delete));
        assert_eq!(a.fields.borrow().len(), 2);
        assert!(matches!(*a.keyboard_action.borrow(), Some(Close)));
    });
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    cx.update(|_, cx| {
        assert!(matches!(
            *app.read(cx).keyboard_action.borrow(),
            Some(Remove)
        ))
    });
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let a = app.read(cx);
        assert_eq!(a.modal, Some(Modal::Chat));
        assert_eq!(a.data.chats.len(), 1);
        assert_eq!(a.editing, a.data.current);
    });
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn failed_streams_keep_partial_text_local_and_retry_only_the_last_active_question(
    cx: &mut TestAppContext,
) {
    cx.add_window(Desktop::new)
        .update(cx, |a, _, cx| {
            a.data = Store::default();
            a.data.model = "test".into();
            a.dispatch(New(String::new()), cx);
            let key = a.data.current.clone();
            a.data.chats[0]
                .messages
                .push(Message::new("user", "Read this note.".into()));
            a.jobs.insert(key.clone(), pending_turn());
            a.receive(&key, Event::Request(json!({"model":"test"})));
            a.receive(
                &key,
                Event::Chunk("Unfinished content".into(), "Private thought".into()),
            );
            a.receive(&key, Event::End(Err("Connection closed.".into())));
            let mut c: Chat =
                serde_json::from_slice(&serde_json::to_vec(&a.data.chats[0]).unwrap()).unwrap();
            assert_eq!(c.failed_question(), Some(0));
            assert_eq!(c.messages[1].content, "Unfinished content");
            assert_eq!(c.messages[1].reasoning, "Private thought");
            assert_eq!(c.messages[1].saved_error, "Connection closed.");
            assert_eq!(c.messages[1].event_range, Some([0, 2]));
            c.repeat_message(0).unwrap();
            assert_eq!(c.messages.len(), 2);
            let body = a.data.request(&c).unwrap().to_string();
            assert_eq!(body.matches("Read this note.").count(), 1);
            for text in [
                "Unfinished content",
                "Private thought",
                "Connection closed.",
            ] {
                assert!(!body.contains(text));
            }
            let mut moved = c.clone();
            moved.move_to("other");
            assert!(moved.failed_question().is_none());
            assert!(moved.repeat_message(0).is_err());
            c.prepare_reply();
            assert_eq!(c.messages.len(), 1);
            assert!(c.error.is_empty());
            assert_eq!(c.events.len(), 2);
            a.data.chats[0] = c;
            let mut task = pending_turn();
            task.first_event = 2;
            task.using_tools = true;
            a.jobs.insert(key.clone(), task);
            a.receive(&key, Event::Request(json!({"model":"test"})));
            a.receive(
                &key,
                Event::Response("Tool decision".into(), "Decision notes".into()),
            );
            a.receive(&key, Event::End(Err("Invalid action.".into())));
            let chat = &a.data.chats[0];
            assert_eq!(chat.failed_question(), Some(0));
            assert!(chat.messages[1].content.is_empty() && chat.messages[1].reasoning.is_empty());
            assert_eq!(
                chat.events[chat.failed_response().unwrap()]["response"],
                "Tool decision"
            );
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn engine_edits_preserve_rows_and_reject_invalid_or_duplicate_entries(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    let n = app.update(cx, |a, cx| {
        a.data = Store::default();
        a.open(Modal::Tool, "search_engine".into());
        let n = a.engines().len();
        assert!(n > 1);
        a.dispatch(Choose("engine_count".into(), (n + 1).to_string()), cx);
        assert_eq!(a.editor.key, format!("engine_name/{n}"));
        n
    });
    cx.run_until_parked();
    app.update(cx, |a, cx| {
        let name = format!("engine_name/{n}");
        let url = format!("engine_url/{n}");
        let original = a.get("engine_name/0").to_string();
        a.put(&name, original.to_uppercase());
        a.put(&url, "https://example.org/?term={query}");
        assert!(a.save(cx).is_err());
        assert!(a.data.ext.engines.is_none());
        a.put(&name, "Index");
        a.put(&url, "https://example.org/no-placeholder");
        assert!(a.save(cx).is_err());
        assert!(a.data.ext.engines.is_none());
        a.put(&url, "https://example.org/?term={query}");
        a.dispatch(Toggle("remove_engine/1".into()), cx);
        a.put("limit", "17");
        a.save(cx).unwrap();
        a.open(Modal::Tool, "search_engine".into());
        let list = a.engines();
        assert_eq!(list.len(), n);
        assert_eq!(list[0].name, original);
        assert_eq!(list[n - 1].name, "Index");
        assert_eq!(list[n - 1].url, "https://example.org/?term={query}");
        assert_eq!(a.get("limit"), "17");
        a.dispatch(Toggle("remove_engine/0".into()), cx);
        assert_eq!(a.editor.key, "engine_name/1");
        for i in (2..n).rev() {
            a.dispatch(Toggle(format!("remove_engine/{i}")), cx);
            assert_eq!(a.editor.key, format!("engine_name/{}", i - 1));
        }
        a.dispatch(Toggle("remove_engine/1".into()), cx);
        assert_eq!(a.editor.key, "#add-engine");
        assert!(a.engines().is_empty());
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    app.update(cx, |a, _| {
        assert_eq!(a.engines().len(), 1);
        assert_eq!(a.editor.key, format!("engine_name/{n}"));
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn opening_a_connection_keeps_the_project_draft_and_only_the_top_dialog_has_focus(
    cx: &mut TestAppContext,
) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update(cx, |a, cx| {
        a.dispatch(Open(Modal::Project, String::new()), cx);
        a.put("name", "Draft project");
        a.put("context", "Keep this text");
        a.dispatch(
            Extra(crate::panels::Operation::Section(
                "Manage connections".into(),
            )),
            cx,
        );
        a.dispatch(Open(Modal::Connection, String::new()), cx);
        a.put("name", "Draft connection");
    });
    cx.run_until_parked();
    app.update(cx, |a, cx| {
        assert_eq!(a.modal, Some(Modal::Connection));
        assert_eq!(a.get("name"), "Draft connection");
        assert!(
            !a.fields
                .borrow()
                .iter()
                .any(|k| k.contains("Manage connections"))
        );
        a.dispatch(Close, cx);
    });
    cx.run_until_parked();
    app.update(cx, |a, cx| {
        assert_eq!(a.modal, Some(Modal::Project));
        assert_eq!(a.panel.section, "Manage connections");
        assert!(!a.fields.borrow().iter().any(|k| k == "name"));
        a.dispatch(Close, cx);
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        let a = app.read(cx);
        assert_eq!(a.get("name"), "Draft project");
        assert_eq!(a.get("context"), "Keep this text");
        assert!(a.fields.borrow().iter().any(|k| k == "name"));
        assert!(a.data.projects.is_empty() && a.data.connections.is_empty());
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn live_status_cannot_supply_a_receipt_or_appear_in_another_run(cx: &mut TestAppContext) {
    cx.add_window(Desktop::new)
        .update(cx, |a, _, _| {
            a.data = Store::default();
            a.data.new_chat(String::new(), "first".into());
            let key = a.data.current.clone();
            a.data.new_chat(String::new(), "second".into());
            let other = a.data.current.clone();
            for id in [&key, &other] {
                a.jobs.insert(id.clone(), pending_turn());
            }
            a.receive(&key, Event::ToolStarted("search".into()));
            assert_eq!(a.jobs[&key].progress.tool.as_deref(), Some("search"));
            assert!(a.jobs[&other].progress.tool.is_none());
            assert!(a.data.chats.iter().all(|c| c.events.is_empty()));
            a.receive(
                &key,
                Event::Tool(
                    json!({"action":{"tool":"search"},"result":{"results":[]}}),
                    None,
                ),
            );
            assert!(a.jobs[&key].progress.tool.is_none());
            use crate::run_steps::Phase;
            assert!(matches!(&a.jobs[&key].progress.model,Phase::Completed(t) if t=="search"));
            a.receive(&key, Event::HistorySegment(2, 4));
            assert!(matches!(a.jobs[&key].progress.model, Phase::History(2, 4)));
            assert!(matches!(a.jobs[&other].progress.model, Phase::Starting));
            assert_eq!(a.data.chats[1].events.len(), 1);
            a.receive(&key, Event::ToolStarted("search".into()));
            a.receive(
                &key,
                Event::Tool(
                    json!({"action":{"tool":"search"},"error":"Timed out"}),
                    None,
                ),
            );
            assert!(matches!(a.jobs[&key].progress.model, Phase::Waiting));
            assert!(a.data.chats[0].events.is_empty());
            assert_eq!(a.data.current, other);
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn follow_up_is_exclusive_and_keeps_a_draft_if_setup_fails(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.data.model = "local".into();
        a.tab = Tab::Agents;
        a.view = crate::View::Chat;
        a.data.new_chat(String::new(), "missing".into());
        let active = a.data.current.clone();
        a.jobs.insert(active.clone(), pending_turn());
        a.load_draft();
        assert_ne!(a.editor.key, "prompt");
        assert!(a.commit_input("prompt", "hidden".into()).is_err());
        a.receive(&active, Event::Attempt("temporary failure".into()));
        assert!(matches!(
            a.jobs[&active].progress.model,
            crate::run_steps::Phase::Retry(1)
        ));
        a.receive(&active, Event::Assessing);
        assert!(matches!(
            a.jobs[&active].progress.model,
            crate::run_steps::Phase::Assessing
        ));
        a.data.new_chat(String::new(), "missing".into());
        let previous = a.data.current.clone();
        a.data.chats[0].updated = 42;
        a.data.chats[0].error = "Previous error".into();
        a.data.chats[0]
            .messages
            .push(Message::new("assistant", "Saved.".into()));
        a.load_draft();
        a.commit_input("prompt", "  Try again  ".into()).unwrap();
        assert!(a.action(Send, cx).unwrap_err().contains("already running"));
        assert_eq!(a.get("prompt"), "  Try again  ");
        a.jobs.remove(&active);
        assert!(a.action(Send, cx).unwrap_err().contains("no longer exists"));
        let c = a.data.chat().unwrap();
        assert_eq!(c.id, previous);
        assert_eq!(c.updated, 42);
        assert_eq!(c.messages.len(), 1);
        assert_eq!(c.error, "Previous error");
        assert_eq!(c.draft, "  Try again  ");
        assert_eq!(a.get("prompt"), c.draft);
        assert!(a.jobs.is_empty());
        a.commit_input("prompt", "😀".repeat(5001)).unwrap();
        assert!(a.action(Send, cx).unwrap_err().contains("10,000"));
        a.jobs.insert(previous.clone(), pending_turn());
        a.load_draft();
        a.receive(&previous, Event::End(Err("Stopped.".into())));
        assert_eq!(a.editor.key, "prompt");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn project_files_require_distinct_access_and_recheck_before_each_save(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    let root = std::env::temp_dir().join(id());
    fs::create_dir_all(root.join("notes")).unwrap();
    let path = root.join("notes/report.txt");
    fs::write(&path, "Original").unwrap();
    fs::write(root.join("notes/other.txt"), "Another").unwrap();
    let exercise = |d: &mut Desktop| {
        d.data = Store::default();
        d.data.connections.push(Connection {
            id: "f".into(),
            folder: root.display().to_string(),
            writable: true,
            write_paths: vec!["notes".into()],
            ..Default::default()
        });
        d.data.projects.push(Project {
            id: "p".into(),
            name: "Test".into(),
            tools: vec!["list_files".into()],
            connections: vec!["f".into()],
            ..Default::default()
        });
        d.data.new_chat("p".into(), String::new());
        d.data.chats[0].options = Some([false; 4]);
        let key = d.data.current.clone();
        let mut job = pending_turn();
        job.connections = vec!["f".into()];
        d.jobs.insert(key.clone(), job);
        let input = |action: &str| json!({"tool":"project_files","action":action,"connection":"f","path":"notes/report.txt"});
        let run = |s: &Store, a: &serde_json::Value| {
            engine::tool(&s.scoped(&s.chats[0]).unwrap(), &s.connections, a, "p").map(|v| v.0)
        };
        assert!(run(&d.data, &input("read")).is_err());
        assert!(!d.data.connections[0].auto_save_files);
        d.data.projects[0].tools = vec!["project_files".into()];
        let mut list = input("list");
        list["path"] = json!("notes");
        list["limit"] = json!(1);
        assert_eq!(run(&d.data, &list).unwrap()["entryCount"], 2);
        let mut search = input("search");
        search["query"] = json!("rig");
        assert_eq!(run(&d.data, &search).unwrap()["matches"][0]["offset"], 1);
        let original = run(&d.data, &input("read")).unwrap();
        assert_eq!(original["text"], "Original");
        let mut patch = input("patch");
        patch["version"] = original["version"].clone();
        patch["find"] = json!("Original");
        patch["replace"] = json!("Edited");
        let draft = run(&d.data, &patch).unwrap();
        assert_eq!(draft["requires_user_review"], true);
        let mut record = json!({"action":patch,"result":draft});
        assert!(d.data.commit_project_file(&key, &mut record).is_err());
        d.data.connections[0].auto_save_files = true;
        d.data.projects[0].tools = vec!["code".into(), "read_file".into()];
        assert!(d.data.commit_project_file(&key, &mut record).is_err());
        d.data.projects[0].tools = vec!["project_files".into()];
        d.data.connections[0].immutable = vec!["notes".into()];
        assert!(d.data.commit_project_file(&key, &mut record).is_err());
        d.data.connections[0].immutable.clear();
        fs::write(&path, "Changed elsewhere").unwrap();
        assert!(d.data.commit_project_file(&key, &mut record).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "Changed elsewhere");
        fs::write(&path, "Original").unwrap();
        d.persist();
        let (tx, rx) = std::sync::mpsc::channel();
        d.receive(&key, Event::ProjectEdit(record, tx));
        assert_eq!(rx.recv().unwrap().unwrap()["saved"], true);
        assert_eq!(fs::read_to_string(&path).unwrap(), "Edited");
        let c = &d.data.chats[0];
        assert_eq!(c.edits.len(), 1);
        assert_eq!(c.edits[0].lines[0].2, "Original");
        assert_eq!(c.edits[0].lines[1].2, "Edited");
        assert_eq!(c.events[c.edits[0].event]["result"]["draft"], false);
        assert!(run(&d.data, &patch).is_err());
        for (op, path) in [("mkdir", "notes/sub"), ("create", "notes/sub/item.txt")] {
            let mut a = input(op);
            a["path"] = json!(path);
            if op == "create" {
                a["text"] = json!("Text")
            }
            let result = run(&d.data, &a).unwrap();
            crate::project_files::normalize(&mut a, &d.data.scoped(&d.data.chats[0]).unwrap())
                .unwrap();
            let mut record = json!({"action":a,"result":result});
            d.data.commit_project_file(&key, &mut record).unwrap();
            assert!(d.data.commit_project_file(&key, &mut record).is_err());
        }
        assert_eq!(
            fs::read_to_string(root.join("notes/sub/item.txt")).unwrap(),
            "Text"
        );
        for path in [
            "notes/../../other",
            "private.txt",
            "notes/.git/hooks/x",
            "notes/.backbone/chat.json",
        ] {
            assert!(run(&d.data,&json!({"toolId":"builtin-project-files","input":{"action":"create","path":path,"connectionId":"f","text":"x"}})).is_err());
        }
        for a in [
            json!({"toolId":"builtin-project-files","input":{"action":"list","connectionId":"f"},"answer":"x"}),
            json!({"tool":"project_files","action":"read","connection":"f","connectionId":"f","path":"notes/report.txt"}),
            json!({"tool":"project_files","action":"create","connection":"f","path":"notes/unwanted","content":"untrusted","create":true}),
        ] {
            assert!(run(&d.data, &a).is_err());
        }
    };
    app.update_in(cx, |d, _, _| exercise(d));
    fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn project_files_use_one_model_decision_and_receipt_per_operation(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(id());
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("log.txt"), "First").unwrap();
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let replies = std::thread::spawn(move || {
        for step in 0..4 {
            answer_fixture(&listener, |body| {
                let previous = body["messages"].as_array().unwrap().last().unwrap()["content"]
                    .as_str()
                    .unwrap();
                let input = match step {
                    0 => json!({"connectionId":"f","action":"read","path":"log.txt"}),
                    1 => {
                        assert!(
                            previous.contains("First")
                                && previous.contains(&engine::version("First"))
                        );
                        json!({"connectionId":"f","action":"patch","path":"log.txt","version":engine::version("First"),"find":"First","replace":"Second"})
                    }
                    2 => {
                        assert!(previous.contains("\"saved\":true"));
                        json!({"connectionId":"f","action":"create","path":"copy.txt","text":"Second"})
                    }
                    _ => {
                        assert!(previous.contains("\"saved\":true"));
                        return "Saved".into();
                    }
                };
                json!({"toolId":"builtin-project-files","input":input}).to_string()
            });
        }
    });
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    let exercise = |d: &mut Desktop| {
        d.data = Store::default();
        d.data.connections.push(Connection {
            id: "f".into(),
            folder: root.display().to_string(),
            writable: true,
            write_paths: vec![".".into()],
            auto_save_files: true,
            ..Default::default()
        });
        let agent = Agent {
            name: "Editor".into(),
            instructions: "Update the note.".into(),
            connections: vec!["f".into()],
            tools: vec!["project_files".into()],
            scheduled: false,
            ..Default::default()
        };
        d.data.new_chat(String::new(), agent.id.clone());
        d.data.agents.push(agent.into());
        let key = d.data.current.clone();
        let mut job = pending_turn();
        job.connections.push("f".into());
        d.jobs.insert(key.clone(), job);
        d.persist();
        let scope = d.data.scoped(&d.data.chats[0]).unwrap();
        let task = engine::Task {
            server,
            scope: Scope {
                steps: 3,
                minutes: 1,
                ..scope
            },
            body: json!({"model":"fixture","messages":[{"role":"user","content":"Use the selected folder."}]}),
            owner: "test".into(),
            connections: d.data.connections.clone(),
            paused: Default::default(),
        };
        let (tx, rx) = async_channel::unbounded();
        let worker = std::thread::spawn(move || task.run(&tx, Cancel::default()));
        while let Ok(e) = rx.recv_blocking() {
            d.receive(&key, e)
        }
        worker.join().unwrap().unwrap();
        let c = &d.data.chats[0];
        assert_eq!(c.edits.len(), 2);
        assert_eq!(
            c.events
                .iter()
                .filter(|e| e["action"]["tool"] == "project_files")
                .count(),
            3
        );
        assert_eq!(fs::read_to_string(root.join("log.txt")).unwrap(), "Second");
        assert_eq!(fs::read_to_string(root.join("copy.txt")).unwrap(), "Second");
    };
    app.update_in(cx, |d, _, _| exercise(d));
    replies.join().unwrap();
    fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn file_previews_follow_pointer_focus_escape_and_turn_boundaries(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |d, _, cx| {
        d.data.new_chat(String::new(), String::new());
        d.data.connections.push(Connection {
            id: "f".into(),
            name: "Documents".into(),
            ..Default::default()
        });
        let c = &mut d.data.chats[0];
        let action =
            json!({"action":{"tool":"project_files","connection":"f","path":"summary.txt"}});
        let mut other = action.clone();
        other["action"]["workspaceId"] = json!("draft");
        c.events = vec![action.clone(), other, action];
        c.edits
            .push(crate::changes::Saved::capture(0, "one", "two", false));
        c.edits
            .push(crate::changes::Saved::capture(1, "two", "three", false));
        let mut m = Message::new("assistant", "Edited.".into());
        m.event_range = Some([0, 2]);
        c.messages.push(m);
        d.go(crate::View::Chat);
        cx.notify()
    });
    cx.run_until_parked();
    let position = cx.update(|_, cx| {
        let d = app.read(cx);
        assert_eq!(d.visible_edits(d.data.chat().unwrap(), 0).len(), 1);
        d.panel.file_preview.bounds.borrow()[&crate::changes::FileRef::Event(0)].center()
    });
    cx.simulate_mouse_move(position, None, gpui::Modifiers::default());
    cx.run_until_parked();
    let opened = |cx: &mut gpui::VisualTestContext| {
        cx.update(|_, cx| app.read(cx).panel.file_preview.open.is_some())
    };
    assert!(opened(cx));
    cx.simulate_keystrokes("escape");
    assert!(!opened(cx));
    cx.simulate_keystrokes("enter");
    assert!(opened(cx));
    cx.simulate_keystrokes("escape shift-tab");
    assert!(opened(cx));
    app.update_in(cx, |d, _, cx| {
        d.close_changes(false);
        let mut next = Message::new("assistant", "Read.".into());
        next.event_range = Some([2, 3]);
        d.data.chats[0].messages.push(next);
        d.focus_field("#file-changes/0");
        assert!(d.panel.file_preview.open.is_none());
        assert!(d.visible_edits(&d.data.chats[0], 0).is_empty());
        assert_eq!(d.data.chats[0].edits.len(), 2);
        cx.notify()
    });
}

#[test]
fn catalog_decisions_respect_current_tool_grants_and_cannot_redirect() {
    let mut s = Store::default();
    let mut p = Project {
        id: "p".into(),
        tools: vec![
            "search".into(),
            "save_page".into(),
            "code".into(),
            "hyper_web_crawler".into(),
        ],
        ..Default::default()
    };
    let custom = crate::capabilities::Definition {
        id: "custom".into(),
        enabled: true,
        input_type: "argv".into(),
        ..Default::default()
    };
    p.tools.push(custom.id.clone());
    s.ext.catalog.push(custom);
    s.projects.push(p);
    s.new_chat("p".into(), String::new());
    s.chats[0].options = Some([false; 4]);
    let resolve = |s: &Store, mut v: serde_json::Value| -> Result<serde_json::Value> {
        crate::decisions::normalize(&mut v, &s.scoped(&s.chats[0])?)?;
        Ok(v)
    };
    for (id, input, expected) in [
        (
            "builtin-search-google",
            json!("example"),
            json!({"tool":"search","query":"example"}),
        ),
        (
            "builtin-word-to-code",
            json!({"language":"JavaScript","instructions":"Print the arguments."}),
            json!({"tool":"code","language":"JavaScript","instructions":"Print the arguments."}),
        ),
        (
            "builtin-page-app-builder",
            json!("Create a guide"),
            json!({"tool":"save_page","instructions":"Create a guide"}),
        ),
        (
            "custom",
            json!(["one", "two"]),
            json!({"tool":"custom","input":["one","two"]}),
        ),
        (
            "builtin-hyper-web-crawler",
            json!({"action":"status"}),
            json!({"tool":"hyper_web_crawler","action":"status"}),
        ),
    ] {
        let v = json!({"toolId":id,"input":input});
        assert_eq!(crate::decisions::enforced(&v.to_string()).unwrap(), None);
        assert_eq!(resolve(&s, v).unwrap(), expected);
    }
    for invalid in [
        json!({"toolId":"builtin-search-google","input":{"query":"x","extra":5}}),
        json!({"toolId":"builtin-search-google","input":{"tool":"code"}}),
        json!({"toolId":"builtin-search-google","input":"x","answer":"y"}),
        json!({"toolId":"builtin-computer-use","input":{"action":"inspect"}}),
        json!({"toolId":"builtin-hyper-web-crawler","input":"run"}),
        json!({"toolId":"unknown"}),
    ] {
        assert!(resolve(&s, invalid).is_err())
    }
    let search = json!({"toolId":"builtin-search-google","input":"example"});
    s.ext.disabled.push("search".into());
    assert!(resolve(&s, search.clone()).is_err());
    s.ext.disabled.clear();
    s.ext.catalog.push(crate::capabilities::Definition {
        id: "builtin-search-google".into(),
        archived: true,
        ..Default::default()
    });
    assert!(resolve(&s, search).is_err());
}
#[cfg(feature = "snapshots")]
#[test]
fn catalog_model_replies_preserve_raw_calls_and_scope_saved_notes() {
    let mut s = Store::default();
    for project in ["a", "b"] {
        s.projects.push(Project {
            id: project.into(),
            tools: vec!["hyper_web_crawler".into()],
            ..Default::default()
        })
    }
    for (project, save, present) in [("a", true, true), ("b", false, false), ("a", false, true)] {
        s.new_chat(project.into(), String::new());
        let id = s.current.clone();
        s.chats.iter_mut().find(|c| c.id == id).unwrap().options = Some([false; 4]);
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let fixture = std::thread::spawn(move || {
            answer_fixture(&listener, |_| {
                let input = if save {
                    json!({"action":"remember","key":"question","kind":"question","text":"Which archive?","status":"open"})
                } else {
                    json!({"action":"status"})
                };
                let mut raw =
                    json!({"toolId":"builtin-hyper-web-crawler","input":input}).to_string();
                if save {
                    raw.push_str(" } }");
                }
                raw
            });
            answer_fixture(&listener, |body| {
                let exact = body["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .rev()
                    .find(|m| m["role"] == "assistant")
                    .unwrap()["content"]
                    .as_str()
                    .unwrap();
                let normalized: serde_json::Value = serde_json::from_str(exact).unwrap();
                assert_eq!(normalized["toolId"], "builtin-hyper-web-crawler");
                let reply = body["messages"].as_array().unwrap().last().unwrap()["content"]
                    .as_str()
                    .unwrap();
                let result: serde_json::Value =
                    serde_json::from_str(reply.lines().nth(1).unwrap()).unwrap();
                assert_eq!(result["toolId"], "builtin-hyper-web-crawler");
                if save {
                    assert_eq!(result["saved"], true)
                } else {
                    assert_eq!(
                        result["rows"].as_array().unwrap().len(),
                        usize::from(present)
                    );
                }
                assert_eq!(reply.contains("Which archive?"), present);
                json!({"answer":"Checked."}).to_string()
            });
        });
        let (tx, rx) = async_channel::unbounded();
        let scope = s.scoped(s.chat().unwrap()).unwrap();
        let task = engine::Task {
            server,
            body: json!({"model":"test","messages":[{"role":"user","content":"Inspect the notes."}]}),
            scope: Scope {
                steps: 2,
                minutes: 1,
                ..scope
            },
            connections: vec![],
            owner: project.into(),
            paused: Default::default(),
        };
        task.run(&tx, Cancel::default()).unwrap();
        fixture.join().unwrap();
        let mut answer = None;
        let mut raw = false;
        let mut repaired = false;
        while let Ok(event) = rx.try_recv() {
            match event {
                Event::Request(body) => s
                    .chats
                    .iter_mut()
                    .find(|c| c.id == id)
                    .unwrap()
                    .events
                    .push(json!({"request":body,"project":project,"agent":"","scope":"project"})),
                Event::Response(text, _) => {
                    raw |= text.contains("builtin-hyper-web-crawler")
                        && (!save || text.ends_with(" } }"))
                }
                Event::Decision(v) if v["normalization"]["removed"] == 2 => repaired = true,
                Event::Tool(receipt, _) => {
                    assert_eq!(receipt["action"]["tool"], "hyper_web_crawler");
                    s.chats
                        .iter_mut()
                        .find(|c| c.id == id)
                        .unwrap()
                        .events
                        .push(receipt);
                }
                Event::Final(text) => answer = Some(text),
                _ => {}
            }
        }
        assert!(raw);
        assert_eq!(repaired, save);
        assert_eq!(answer.as_deref(), Some("Checked."));
        s = serde_json::from_value(json!(s)).unwrap();
    }
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn code_follows_the_current_chat_once_and_preserves_local_edits(cx: &mut TestAppContext) {
    use crate::View;
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx,|a,_,_|{
        a.data=Store::default();
        a.tab=Tab::Code;
        a.data.new_chat(String::new(),String::new());
        let key=a.data.current.clone();
        a.go(View::Files);
        a.jobs.insert(key.clone(),pending_turn());
        let output=|source:&str|Event::Tool(json!({"action":{"tool":"code"},"result":{"program":{"language":"Rust","filename":"main.rs","source":source}}}),None);
        a.put("prompt","Next");
        a.editor=crate::Editor::new("prompt",2);
        a.receive(&key,output("first"));
        assert_eq!(a.get("source"),"first");
        assert_eq!(a.get("prompt"),"Next");
        assert_eq!(a.editor.key,"prompt");
        assert_eq!(a.panel.tabs.len(),1);
        assert!(!a.panel.chat_files.path.is_empty());
        assert!(a.terminal.is_none());
        let first=a.panel.single.clone().unwrap();
        a.put("source","unsaved");
        a.receive(&key,output("second"));
        assert_eq!(a.get("source"),"unsaved");
        assert!(a.generated_candidate().is_some());
        a.put("source","first");
        a.follow_generated();
        assert_eq!(a.get("source"),"second");
        a.open_one(&first).unwrap();
        a.go(View::Chat);
        a.go(View::Files);
        assert_eq!(a.get("source"),"first");
        a.data.new_chat(String::new(),String::new());
        a.go(View::Files);
        a.receive(&key,output("third"));
        assert!(a.file.is_empty());
        a.data.current=key;
        a.go(View::Files);
        assert_eq!(a.get("source"),"third");
        assert!(a.generated_candidate().is_none());
    })
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn workspace_pages_keep_project_and_agent_boundaries_while_editing(cx: &mut TestAppContext) {
    use crate::{
        View,
        panels::{Layer, show},
    };
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.data.new_chat("alpha".into(), String::new());
        a.go(View::Workspace);
        for (id, owner, private_tree) in [
            ("own", "alpha", false),
            ("other", "beta", false),
            ("private", "agent", true),
            ("invalid", "alpha", true),
        ] {
            a.data.pages.push(Page {
                id: id.into(),
                owner: owner.into(),
                private_tree,
                title: "Report".into(),
                html: "<p>Version one</p>".into(),
                ..Default::default()
            });
        }
        for key in ["other", "private", "invalid"] {
            assert!(a.scoped_page(key).is_none());
            assert!(a.action(SelectPage(key.into()), cx).is_err());
            assert!(a.action(Open(Modal::Page, key.into()), cx).is_err());
            assert!(a.action(show(Layer::InspectionReport, key), cx).is_err());
            a.panel.overlay = None;
        }
        a.action(Open(Modal::Page, "own".into()), cx).unwrap();
        a.put("html", "<p>Draft</p>");
        a.data.pages[0].html = "<p>New version</p>".into();
        assert!(a.action(Save, cx).is_err());
        assert_eq!(a.get("html"), "<p>Draft</p>");
        assert_eq!(a.data.pages[0].html, "<p>New version</p>");
        a.action(Close, cx).unwrap();
        a.action(Open(Modal::Page, "own".into()), cx).unwrap();
        a.data.new_chat("beta".into(), String::new());
        assert!(a.action(Save, cx).is_err());
        assert!(a.scoped_page("own").is_none());
        a.action(Close, cx).unwrap();
        a.action(Open(Modal::Page, String::new()), cx).unwrap();
        a.put("name", "Notes");
        a.put("html", "<p>Saved</p>");
        a.action(Save, cx).unwrap();
        assert_eq!(a.data.chat().unwrap().preview_page, a.page);
        assert_eq!(a.scoped_page(&a.page).unwrap().owner, "beta");
        a.go(View::Chat);
    })
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn draft_change_markers_follow_the_workspace_and_never_enter_chat_feedback(
    cx: &mut TestAppContext,
) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx,|a,_,_|{
        a.data=Store::default();
        a.data.new_chat(String::new(),String::new());
        let id=a.data.current.clone();
        a.jobs.insert(id.clone(),pending_turn());
        let event=|key:&str|json!({"action":{"tool":"project_files","connection":"one","path":"report.md","workspaceId":key},"result":{"repositoryDraft":{"scope":"private draft","savedFile":"report.md"}}});
        a.receive(&id,Event::Tool(event("old"),None));
        a.receive(&id,Event::DraftSaved(event("new"),crate::changes::Saved::capture(0,"Original fragment","New fragment",false)));
        let chat=a.data.chat().unwrap();
        assert!(a.visible_edits(chat,0).is_empty());
        assert_eq!(a.visible_edits(chat,1)[0].event,1);
        assert!(!json!(chat.events).to_string().contains("Original fragment"));
        assert!(!a.data.request(chat).unwrap().to_string().contains("New fragment"));
        assert!(a.reveal_target(1).is_err());
    })
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn adding_mail_keeps_the_inbox_open_and_rolls_back_failed_context_writes(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation::AddMessage};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.data.projects.push(Project {
            id: "one".into(),
            context: "existing".into(),
            ..Default::default()
        });
        a.data.ext.mail.push(crate::Account {
            id: "mail".into(),
            project: "one".into(),
            ..Default::default()
        });
        a.put("project_account", "one");
        a.panel.overlay = Some(Layer::Inbox);
        a.panel.key = "mail".into();
        a.panel.list = json!({"messages":[{"id":"1"},{"id":"2"}]});
        a.panel.message = json!({"id":"1","body":"Private excerpt","textAvailable":false});
        assert!(a.operation(AddMessage, cx).is_err());
        a.panel.message["textAvailable"] = json!(true);
        a.operation(AddMessage, cx).unwrap();
        assert!(a.data.mail_added("mail", &a.panel.message));
        assert!(a.panel.overlay == Some(Layer::Inbox));
        assert_eq!(a.panel.list["messages"][1]["id"], "2");
        let before = a.data.projects[0].context.clone();
        a.panel.message = json!({"id":"2","body":"Another excerpt"});
        let dir = a.profile.as_ref().unwrap().dir.clone();
        let blocked = dir.join("not-a-directory");
        fs::write(&blocked, "blocked").unwrap();
        a.profile.as_mut().unwrap().dir = blocked;
        assert!(a.operation(AddMessage, cx).is_err());
        assert!(a.dirty && !a.recovery.failure.is_empty());
        assert_eq!(a.data.projects[0].context, before);
        assert!(!a.data.mail_added("mail", &a.panel.message));
        assert_eq!(a.panel.message["id"], "2");
        a.profile.as_mut().unwrap().dir = dir;
        assert_eq!(
            a.profile.as_ref().unwrap().load().unwrap().projects[0].context,
            before
        );
    })
}

#[test]
fn mailbox_labels_distinguish_ambiguous_names_within_each_project() {
    let account = |id: &str, project: &str, email: &str| crate::Account {
        id: id.into(),
        project: project.into(),
        email: email.into(),
        provider: "Gmail".into(),
        ..Default::default()
    };
    let mut accounts = vec![
        account("a", "p", "work@example.org"),
        account("b", "other", "work@example.com"),
    ];
    assert_eq!(crate::mail::mailbox_name(&accounts[0], &accounts), "work");
    accounts.push(account("c", "p", "Work@example.net"));
    assert_eq!(
        crate::mail::mailbox_name(&accounts[0], &accounts),
        "work@example.org"
    );
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn activity_preserves_unread_on_save_failure_and_reports_paused_runs(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        a.data = Store::default();
        for id in ["one", "two", "three"] {
            a.data.chats.push(crate::Chat {
                id: id.into(),
                unread: true,
                agent: "research".into(),
                ..Default::default()
            });
        }
        let job = pending_turn();
        job.paused.store(true, std::sync::atomic::Ordering::Release);
        a.jobs.insert("one".into(), job);
        assert_eq!(a.activity_label(&a.data.chats[0]), "Paused");
        a.jobs.clear();
        a.mark_activity(Some("one")).unwrap();
        let dir = a.profile.as_ref().unwrap().dir.clone();
        let blocked = dir.join("unavailable");
        fs::write(&blocked, "blocked").unwrap();
        a.profile.as_mut().unwrap().dir = blocked;
        assert!(a.mark_activity(None).is_err());
        assert!(!a.data.chats[0].unread);
        assert!(a.data.chats[1..].iter().all(|c| c.unread));
        a.profile.as_mut().unwrap().dir = dir;
        assert_eq!(
            a.profile.as_ref().unwrap().load().unwrap().unread().len(),
            2
        );
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn history_switches_within_project_and_keeps_drafts_on_failed_save(cx: &mut TestAppContext) {
    use crate::panels::{Layer, show};
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        for key in ["alpha", "beta"] {
            a.data.projects.push(Project {
                id: key.into(),
                name: key.into(),
                ..Default::default()
            });
        }
        for (id, owner) in [
            ("other", "beta"),
            ("old", "alpha"),
            ("next", "alpha"),
            ("current", "alpha"),
        ] {
            a.data.chats.push(Chat {
                id: id.into(),
                project: owner.into(),
                draft: format!("{id} draft"),
                unread: true,
                ..Default::default()
            });
        }
        a.dispatch(Select("current".into()), cx);
        a.dispatch(show(Layer::Records, "alpha"), cx);
        a.put("ext_record/current", "true");
        a.put("ext_record/old", "true");
        a.dispatch(Save, cx);
        assert!(a.error.is_empty(), "{}", a.error);
        assert_eq!(a.data.current, "next");
        assert_eq!(a.get("prompt"), "next draft");
        assert!(a.panel.overlay == Some(Layer::Records));
        assert_eq!(a.editor.key, "#history/false");
        assert!(!a.yes("ext_record/old"));
        let saved = a.profile.as_ref().unwrap().load().unwrap();
        assert_eq!(saved.current, "next");
        assert!(!saved.chat().unwrap().unread);
        assert!(saved.chats[1].archived && saved.chats[3].archived);
        assert_eq!(saved.chats[3].draft, "current draft");
        a.dispatch(Choose("ext_archived".into(), "true".into()), cx);
        a.put("ext_record/current", "true");
        a.dispatch(Save, cx);
        assert_eq!(a.editor.key, "#history/true");
        a.dispatch(Close, cx);
        assert_eq!(a.editor.key, "#row-menu/project/alpha");
        a.dispatch(Archive("next".into()), cx);
        assert_eq!(a.data.current, "current");
        assert_eq!(a.get("prompt"), "current draft");
        a.dispatch(show(Layer::Records, "alpha"), cx);
        a.put("ext_record/current", "true");
        let dir = a.profile.as_ref().unwrap().dir.clone();
        let blocked = dir.join("blocked");
        fs::write(&blocked, "blocked").unwrap();
        a.profile.as_mut().unwrap().dir = blocked;
        a.dispatch(Save, cx);
        assert!(!a.error.is_empty());
        assert!(a.yes("ext_record/current"));
        assert!(!a.data.chat().unwrap().archived);
        assert_eq!(a.data.current, "current");
        assert_eq!(a.get("prompt"), "current draft");
        a.profile.as_mut().unwrap().dir = dir;
        a.recovery.failure.clear();
        a.dispatch(Save, cx);
        assert!(a.data.current.is_empty());
        assert!(a.get("prompt").is_empty());
        assert!(!a.data.chats[0].archived);
    });
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn history_protects_open_edits_and_returns_to_agent_overview(cx: &mut TestAppContext) {
    use crate::panels::{Layer, show};
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.data.chats.push(Chat {
            id: "run".into(),
            agent: "owner".into(),
            ..Default::default()
        });
        a.dispatch(Select("run".into()), cx);
        a.view = crate::View::Files;
        a.file = "notes.txt".into();
        a.put("source", "unsaved");
        a.dispatch(Archive("run".into()), cx);
        assert!(!a.data.chats[0].archived);
        assert_eq!(a.get("source"), "unsaved");
        a.original = "unsaved".into();
        a.dispatch(show(Layer::Runs, "owner"), cx);
        a.put("ext_record/run", "true");
        a.dispatch(Save, cx);
        assert!(a.data.chats[0].archived);
        assert_eq!(a.panel.agent_page, "owner");
        assert!(a.view == crate::View::Agents && a.panel.overlay == Some(Layer::Runs));
        a.dispatch(Close, cx);
        assert_eq!(a.editor.key, "#row-menu/agent/owner");
    });
}

#[test]
fn fresh_file_reads_restore_the_model_repair_budget_in_scope() {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let root = std::env::temp_dir().join(id());
    fs::create_dir(&root).unwrap();
    fs::write(root.join("note.txt"), "AB").unwrap();
    let responder = std::thread::spawn(move || {
        for index in 0..5 {
            answer_fixture(&listener, |body| {
                assert_eq!(body["model"], "selected");
                let last = body["messages"].as_array().unwrap().last().unwrap()["content"]
                    .as_str()
                    .unwrap();
                if index == 1 || index == 3 {
                    assert!(
                        last.contains("authorizedFolderIds") && last.contains("allowed-folder")
                    );
                    assert!(last.contains("Connection not authorized."));
                    assert!(!last.contains("excluded-folder"));
                }
                if index == 4 {
                    return "Finished".into();
                }
                json!({"tool":"project_files","connection":if index%2==0{"wrong"}else{"allowed-folder"},"action":"read","path":"note.txt","offset":if index==3{1}else{0},"limit":1}).to_string()
            });
        }
    });
    let mut scope = Scope {
        tools: vec!["project_files".into()],
        connections: vec!["allowed-folder".into()],
        steps: 4,
        minutes: 1,
        ..Default::default()
    };
    scope.grants.policy.repairs = 1;
    scope.grants.policy.unchanged = 2;
    let (tx, rx) = async_channel::unbounded();
    let connections = ["allowed-folder", "excluded-folder"]
        .into_iter()
        .map(|id| Connection {
            id: id.into(),
            folder: root.to_string_lossy().into(),
            ..Default::default()
        })
        .collect();
    let task = engine::Task {
        server,
        scope,
        connections,
        owner: "fixture".into(),
        paused: Default::default(),
        body: json!({"model":"selected","messages":[{"role":"user","content":"Read the file."}]}),
    };
    task.run(&tx, Cancel::default()).unwrap();
    responder.join().unwrap();
    let mut results = vec![];
    while let Ok(event) = rx.try_recv() {
        if let Event::Tool(v, _) = event {
            results.push(v);
        }
    }
    assert_eq!(results.len(), 4);
    assert!(results[0]["error"].is_string() && results[2]["error"].is_string());
    assert_eq!(results[1]["result"]["text"], "A");
    assert_eq!(results[3]["result"]["text"], "B");
    fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn popup_navigates_long_lists_commits_once_and_keeps_tab_order(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.models = (0..45).map(|i| format!("test-{i}")).collect();
        a.data.model = "test-0".into();
        a.go(crate::View::Model);
        a.focus_field("#combo/model");
        cx.notify();
    });
    cx.run_until_parked();
    let before = cx.update(|_, cx| app.read(cx).fields.borrow().clone());
    for key in ["down", "end", "escape"] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
    }
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.data.model, "test-0");
        assert_eq!(a.editor.key, "#combo/model");
        assert!(a.panel.dropdown.is_empty());
    });
    for key in ["space", "end", "up", "enter"] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
    }
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.data.model, "test-43");
        assert_eq!(a.editor.key, "#combo/model");
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let point = cx.update(|_, cx| {
        let a = app.read(cx);
        let state = a.panel.picker.borrow();
        let scroll = &state.as_ref().unwrap().scroll;
        let point = scroll.bounds_for_item(42).unwrap().center() + scroll.offset();
        assert!(scroll.bounds().contains(&point));
        point
    });
    cx.simulate_click(point, gpui::Modifiers::default());
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.data.model, "test-42");
        assert!(a.panel.dropdown.is_empty());
    });
    for key in ["up", "home", "tab"] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
    }
    app.update_in(cx, |a, _, _| {
        let i = before.iter().position(|s| s == "#combo/model").unwrap();
        assert_eq!(a.editor.key, before[i + 1]);
        assert!(a.panel.dropdown.is_empty());
        assert_eq!(a.data.model, "test-42");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn popup_skips_disabled_choices_and_escape_keeps_the_form_open(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |a, _, cx| {
        a.dispatch(Open(Modal::Connection, String::new()), cx);
        a.focus_field("#combo/connection_type");
        cx.notify();
    });
    cx.run_until_parked();
    for key in ["enter", "end", "escape", "y", "down", "enter"] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
    }
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.modal, Some(Modal::Connection));
        assert!(a.panel.dropdown.is_empty());
        assert_eq!(a.get("connection_type"), "Model server");
        assert!(a.data.connections.is_empty());
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn multiline_scroll_survives_focus_changes_and_resets_for_new_content(cx: &mut TestAppContext) {
    use gpui::{point, px};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.go(crate::View::Model);
        a.put("system", "Long test line.\n".repeat(100));
        a.panel.page_scroll.set_offset(point(px(0.), px(-1000.)));
        cx.notify();
    });
    cx.run_until_parked();
    let field = cx.update(|_, cx| app.read(cx).panel.field_scrolls.borrow()["system"].clone());
    assert!(field.max_offset().y > px(700.));
    field.set_offset(point(px(0.), px(-400.)));
    app.update_in(cx, |a, _, cx| {
        a.focus_field("ctx");
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(field.offset().y, px(-400.));
    cx.simulate_click(field.bounds().center(), gpui::Modifiers::default());
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.editor.key, "system");
        assert_eq!(a.editor.scroll.offset().y, px(-400.));
        a.focus_field("ctx");
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert_eq!(
            a.panel.field_scrolls.borrow()["system"].offset().y,
            px(-400.)
        );
        a.put("system", "Another test.\n".repeat(80));
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.panel.field_scrolls.borrow()["system"].offset().y, px(0.));
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn down_opens_the_focused_project_or_agent_menu(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    for (tab, owner) in [(Tab::Chats, "project/one"), (Tab::Agents, "agent/two")] {
        app.update_in(cx, |a, _, cx| {
            a.tab = tab;
            if tab == Tab::Chats {
                a.data.projects.push(Project {
                    id: "one".into(),
                    name: "Review".into(),
                    ..Default::default()
                });
            } else {
                a.data.agents.push(
                    Agent {
                        id: "two".into(),
                        name: "Review".into(),
                        ..Default::default()
                    }
                    .into(),
                );
            }
            a.focus_field(&format!("#row-menu/{owner}"));
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        cx.update(|_, cx| assert_eq!(app.read(cx).panel.dropdown, owner));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|_, cx| {
            let a = app.read(cx);
            assert!(a.panel.dropdown.is_empty() && a.jobs.is_empty());
            assert_eq!(a.editor.key, format!("#row-menu/{owner}"));
        });
    }
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn unread_actions_follow_order_scroll_to_new_items_and_restore_focus(cx: &mut TestAppContext) {
    use crate::{
        View,
        panels::{Operation::*, op},
    };
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        for i in 0..52 {
            a.data.chats.push(Chat {
                id: format!("id-{i}"),
                updated: 1000 - i,
                title: "Title".into(),
                unread: true,
                ..Default::default()
            });
        }
        a.dispatch(Go(View::Activity), cx);
        a.dispatch(op(MarkRead("id-0".into())), cx);
        assert!(a.error.is_empty());
        assert!(!a.dirty);
        assert!(!a.profile.as_ref().unwrap().load().unwrap().chats[0].unread);
        assert_eq!(a.editor.key, "#activity/read/id-1");
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| a.dispatch(op(MoreActivity), cx));
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.editor.key, "#chat/id-51");
        assert!(a.panel.sheet_scroll.offset().y < gpui::px(0.));
        a.data.current = "id-0".into();
        a.jobs.insert(a.data.current.clone(), pending_turn());
        a.panel.activity_limit = 50;
        a.dispatch(op(MoreActivity), cx);
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.editor.key, "#activity/read/id-51");
        assert!(a.fields.borrow().contains(&a.editor.key));
        a.jobs.clear();
        a.data.current.clear();
        a.dispatch(op(MarkRead("id-51".into())), cx);
        assert_eq!(a.editor.key, "#activity/read/id-50");
        a.dispatch(op(MarkAll), cx);
        assert_eq!(a.editor.key, "#activity/close");
        assert!(a.data.unread().is_empty());
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let a = app.read(cx);
        assert_eq!(a.view, View::Chat);
        assert_eq!(a.editor.key, "#activity");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn undo_coalesces_composition_and_restores_the_exact_text_selection(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler;
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.new_chat(String::new(), String::new());
        a.commit_input("prompt", "A🌱B".into()).unwrap();
        a.focus_field("prompt");
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, w, cx| {
        a.set_selected_text_range(1..3, w, cx);
        a.replace_and_mark_text_in_range(None, "o", Some(1..1), w, cx);
        a.replace_and_mark_text_in_range(None, "ou", Some(2..2), w, cx);
        a.replace_text_in_range(None, "桜", w, cx);
        assert_eq!(a.get("prompt"), "A桜B");
    });
    for (key, text, selection) in [
        ("ctrl-z", "A🌱B", 1..3),
        ("ctrl-shift-z", "A桜B", 2..2),
        ("backspace", "AB", 1..1),
        ("ctrl-z", "A桜B", 2..2),
        ("ctrl-z", "A🌱B", 1..3),
        ("ctrl-y", "A桜B", 2..2),
    ] {
        cx.run_until_parked();
        cx.simulate_keystrokes(key);
        app.update_in(cx, |a, w, cx| {
            assert_eq!(a.get("prompt"), text, "{key}");
            assert_eq!(a.data.chat().unwrap().draft, text);
            assert_eq!(
                a.selected_text_range(false, w, cx).unwrap().range,
                selection
            );
            assert_eq!(a.marked_text_range(w, cx), None);
        });
    }
    app.update_in(cx, |a, _, cx| {
        a.put("prompt", "A different draft");
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("ctrl-z");
    cx.update(|_, cx| assert_eq!(app.read(cx).get("prompt"), "A different draft"));
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn benchmark_accepts_custom_names_and_suggests_known_models_without_starting_a_run(
    cx: &mut TestAppContext,
) {
    use gpui::EntityInputHandler;
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.model = "active".into();
        a.data.models = vec!["active".into(), "test-small".into(), "test-large".into()];
        a.go(crate::View::Model);
        a.put("bench", "true");
        a.put("bench_model", "");
        a.focus_field("bench_model");
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, w, cx| a.replace_text_in_range(None, "TEST", w, cx));
    cx.run_until_parked();
    for key in ["down", "enter"] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
    }
    app.update_in(cx, |a, w, cx| {
        assert_eq!(a.get("bench_model"), "test-large");
        assert_eq!(a.editor.key, "bench_model");
        assert!(a.panel.dropdown.is_empty());
        a.replace_text_in_range(Some(0..10), "custom-model", w, cx);
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.get("bench_model"), "custom-model");
        assert!(a.panel.dropdown.is_empty());
        assert_eq!(a.data.model, "active");
        assert!(
            a.panel.bench_stop.is_none() && a.data.ext.benchmarks.is_empty() && a.jobs.is_empty()
        );
        let values = crate::model_stats::benchmark_values(&json!({"tasksPerHour":5999.7}));
        assert_eq!(values[2].1, "6,000");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn unavailable_first_decision_model_stays_visible_but_cannot_be_chosen(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.models = vec!["installed".into()];
        a.data.ext.inference.routine = "missing".into();
        a.go(crate::View::Model);
        a.focus_field("#combo/routine");
        cx.notify();
    });
    cx.run_until_parked();
    for key in ["enter", "end", "escape"] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
    }
    cx.update(|_, cx| assert_eq!(app.read(cx).data.ext.inference.routine, "missing"));
    for key in ["enter", "end", "enter"] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
    }
    cx.update(|_, cx| assert_eq!(app.read(cx).data.ext.inference.routine, "installed"));
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn stream_inspection_is_bound_to_its_chat_and_keeps_events_out_of_model_input(
    cx: &mut TestAppContext,
) {
    use crate::panels::{Layer, Operation::*, op};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.new_chat(String::new(), String::new());
        let mut log = crate::stream_record::Recorder::default();
        for n in 0..70 {
            log.record(
                &json!({"message":{"thinking":"internal fragment","content":"x"},"done":n==69}),
                false,
            );
        }
        let id = a.data.current.clone();
        a.data.chats[0]
            .messages
            .push(Message::new("user", "Question".into()));
        a.data.chats[0].events = vec![
            json!({"request":{"model":"test","stream":true}}),
            json!({"usage":{"complete":true},"modelStream":log.finish()}),
            json!({"response":"x".repeat(70)}),
        ];
        a.dispatch(op(Show(Layer::Flow, id.clone())), cx);
        a.dispatch(op(Detail(1, "stream".into())), cx);
        let stream = a.panel.model_stream.as_ref().unwrap();
        assert_eq!(stream.owner, id);
        assert!(stream.page(1).unwrap().contains("internal fragment"));
        let (key, _) = stream
            .field_choices()
            .into_iter()
            .find(|(_, name)| name == "message.thinking")
            .unwrap();
        a.dispatch(Choose("ext_stream_field".into(), key), cx);
        a.dispatch(Choose("ext_stream_occurrence".into(), "44".into()), cx);
        assert_eq!(a.get("ext_stream_occurrence"), "44");
        a.dispatch(Choose("ext_match".into(), "1".into()), cx);
        assert_eq!(a.get("ext_stream_occurrence"), "0");
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.get("ext_match"), "1");
        let hit = a
            .panel
            .model_stream
            .as_ref()
            .unwrap()
            .occurrences(a.get("ext_stream_field"), 1)
            .unwrap();
        assert_eq!(
            hit[0],
            ("/64/message/thinking".into(), json!("internal fragment"))
        );
        a.dispatch(Choose("ext_stream_field".into(), "".into()), cx);
        assert_eq!(a.get("ext_match"), "0");
        a.dispatch(Close, cx);
        assert!(a.panel.model_stream.is_none());
        assert!(a.panel.overlay == Some(Layer::Flow));
        a.dispatch(Close, cx);
        a.data.model = "local".into();
        let body = a.data.request(a.data.chat().unwrap()).unwrap().to_string();
        assert!(!body.contains("modelStream") && !body.contains("internal fragment"));
        a.data.new_chat(String::new(), String::new());
        a.dispatch(op(Show(Layer::Flow, a.data.current.clone())), cx);
        a.dispatch(op(Detail(1, "stream".into())), cx);
        assert!(a.panel.model_stream.is_none());
        assert!(!a.error.is_empty());
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn chat_retry_restores_work_after_restart_and_cannot_reset_the_tool_limit(cx: &mut TestAppContext) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let responder = std::thread::spawn(move || {
        let mut saved = serde_json::Value::Null;
        for step in 0..4 {
            answer_fixture(&listener, |body| {
                assert_eq!(body["model"], if step < 2 { "first" } else { "second" });
                let action = json!({"tool":"calculate","expression":"3+4"}).to_string();
                match step {
                    0 => action,
                    1 => {
                        saved = body["messages"].clone();
                        assert!(
                            saved.as_array().unwrap().last().unwrap()["content"]
                                .as_str()
                                .unwrap()
                                .contains("Tool result")
                        );
                        String::new()
                    }
                    _ => {
                        assert_eq!(body["messages"], saved);
                        if step == 2 { action } else { "Seven".into() }
                    }
                }
            });
        }
    });
    cx.add_window(Desktop::new)
        .update(cx, |a, _, _| {
            a.data = Store::default();
            a.data.server = server.clone();
            a.data.model = "first".into();
            a.data.ext.inference.tools = 1;
            a.data.projects.push(Project {
                id: "project".into(),
                tools: vec!["calculate".into()],
                memory: "project-specific".into(),
                ..Default::default()
            });
            a.data.new_chat("project".into(), String::new());
            let id = a.data.current.clone();
            a.data.chats[0]
                .messages
                .push(Message::new("user", "What is the sum?".into()));
            let mut tools = 0;
            for round in 0..3 {
                let c = &a.data.chats[0];
                let mut scope = a.data.scoped(c).unwrap();
                let mut body = a.data.scoped_request(c, &scope).unwrap();
                a.data.prepare_chat(c, &mut scope, &mut body).unwrap();
                assert_eq!(scope.steps, 1);
                let mut job = pending_turn();
                job.first_event = c.events.len();
                job.using_tools = true;
                a.jobs.insert(id.clone(), job);
                a.data.chats[0].prepare_reply();
                let task = engine::Task {
                    server: server.clone(),
                    body,
                    scope,
                    owner: "project".into(),
                    connections: vec![],
                    paused: Default::default(),
                };
                let (tx, rx) = async_channel::unbounded();
                let result = task.run(&tx, Cancel::default());
                while let Ok(e) = rx.try_recv() {
                    if matches!(e, Event::Tool(..)) {
                        tools += 1;
                    }
                    a.receive(&id, e);
                }
                assert_eq!(tools, 1);
                match round {
                    0 => assert!(result.is_err()),
                    1 => assert_eq!(result.as_ref().unwrap_err(), "Tool limit reached."),
                    _ => assert!(result.is_ok()),
                }
                a.receive(&id, Event::End(result));
                if round == 0 {
                    a.data = serde_json::from_slice(&serde_json::to_vec(&a.data).unwrap()).unwrap();
                    a.data.model = "second".into();
                    a.data.ext.inference.tools = 9;
                    let blocked = |c: &Chat| {
                        let mut scope = a.data.scoped(c).unwrap();
                        let mut body = a.data.scoped_request(c, &scope).unwrap();
                        assert!(a.data.prepare_chat(c, &mut scope, &mut body).is_err());
                        assert!(!body.to_string().contains("Tool result (untrusted data)"));
                    };
                    let mut modified = a.data.chats[0].clone();
                    modified.options = Some([true, false, false, false]);
                    blocked(&modified);
                    modified.options = None;
                    modified.messages[0].from_browser = true;
                    blocked(&modified);
                    modified.messages[0].from_browser = false;
                    modified
                        .events
                        .push(json!({"action":{"tool":"calculate"},"result":7}));
                    blocked(&modified);
                    modified.events.pop();
                    modified
                        .events
                        .iter_mut()
                        .rev()
                        .find(|e| e["request"].is_object())
                        .unwrap()["request"]["messages"] = json!([]);
                    blocked(&modified);
                    let mut fresh = a.data.chats[0].clone();
                    fresh
                        .messages
                        .push(Message::new("user", "New request".into()));
                    let mut scope = a.data.scoped(&fresh).unwrap();
                    let mut body = a.data.scoped_request(&fresh, &scope).unwrap();
                    a.data.prepare_chat(&fresh, &mut scope, &mut body).unwrap();
                    assert_eq!(scope.steps, 9);
                    assert!(!body.to_string().contains("Tool result (untrusted data)"));
                }
            }
            let c = &a.data.chats[0];
            assert_eq!(c.messages.len(), 2);
            assert_eq!(c.messages[1].content, "Seven");
            assert!(c.chat_retry.is_none());
        })
        .unwrap();
    responder.join().unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn open_files_picker_preserves_edits_and_evicts_the_least_recent_file(cx: &mut TestAppContext) {
    let root = std::env::temp_dir().join(id());
    fs::create_dir(&root).unwrap();
    for index in 0..11 {
        fs::write(root.join(format!("doc{index}")), format!("file {index}")).unwrap();
    }
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.go(crate::View::Files);
        for index in 0..10 {
            a.open_one(&root.join(format!("doc{index}"))).unwrap();
        }
        a.put("source", "uncommitted");
        a.focus_field("#combo/open_files");
        cx.notify();
    });
    cx.run_until_parked();
    for k in ["space", "home", "enter"] {
        cx.simulate_keystrokes(k);
        cx.run_until_parked();
    }
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.file, "doc9");
        assert_eq!(a.get("source"), "uncommitted");
        assert!(!a.error.is_empty());
        a.dispatch(Discard, cx);
        a.focus_field("#combo/open_files");
        cx.notify();
    });
    cx.run_until_parked();
    for k in ["space", "home", "enter"] {
        cx.simulate_keystrokes(k);
        cx.run_until_parked();
    }
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.file, "doc0");
        assert_eq!(a.get("source"), "file 0");
        a.open_one(&root.join("doc10")).unwrap();
        assert_eq!(a.panel.tabs.len(), 10);
        assert!(a.panel.tabs.iter().any(|t| t.file == "doc0"));
        assert!(!a.panel.tabs.iter().any(|t| t.file == "doc1"));
        a.focus_field("#combo/open_files");
        cx.notify();
    });
    cx.run_until_parked();
    for k in ["space", "end", "enter"] {
        cx.simulate_keystrokes(k);
        cx.run_until_parked();
    }
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.panel.tabs.len(), 9);
        assert!(a.file.is_empty());
        assert_eq!(fs::read_to_string(root.join("doc9")).unwrap(), "file 9");
        assert!(a.data.connections.is_empty());
    });
    fs::remove_dir_all(root).unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn tab_order_only_offers_send_for_an_available_model_and_valid_draft(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    for (agent, model, text, enabled) in [
        (false, "", "Draft", false),
        (false, "local", "   ", false),
        (false, "local", "Question", true),
        (true, "local", "", false),
        (true, "local", "Question", true),
        (true, "local", &"🙂".repeat(5001), false),
    ] {
        app.update_in(cx, |a, _, cx| {
            a.data = Store::default();
            a.data.model = model.into();
            a.tab = if agent { Tab::Agents } else { Tab::Chats };
            a.view = crate::View::Chat;
            a.data.new_chat(
                String::new(),
                if agent {
                    "fixture".into()
                } else {
                    String::new()
                },
            );
            a.data.chats[0]
                .messages
                .push(Message::new("assistant", "Complete".into()));
            a.put("prompt", text);
            a.focus_field("prompt");
            cx.notify();
        });
        cx.run_until_parked();
        app.update_in(cx, |a, _, _| {
            let fields = a.fields.borrow();
            assert!(fields.iter().any(|k| k == "prompt"));
            assert_eq!(fields.iter().any(|k| k == "#composer/send"), enabled);
            assert_eq!(a.get("prompt"), text);
            assert!(a.jobs.is_empty());
        });
    }
}

#[cfg(all(feature = "snapshots", unix))]
#[gpui::test]
fn clear_terminal_only_affects_completed_output_in_the_visible_workspace(cx: &mut TestAppContext) {
    use crate::desktop_menu::{self, ClearTerminalOutput};
    cx.update(desktop_menu::install);
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.go(crate::View::Files);
        let mut t = crate::terminal::sample();
        t.finished = false;
        a.terminal = Some(t);
        cx.notify();
    });
    cx.run_until_parked();
    cx.dispatch_action(ClearTerminalOutput);
    app.update_in(cx, |a, _, cx| {
        a.terminal.as_mut().unwrap().finished = true;
        a.modal = Some(Modal::Tool);
        cx.notify();
    });
    cx.dispatch_action(ClearTerminalOutput);
    app.update_in(cx, |a, _, cx| {
        assert!(a.terminal.is_some());
        a.modal = None;
        a.focus_field("prompt");
        cx.notify();
    });
    cx.dispatch_action(ClearTerminalOutput);
    cx.update(|_, cx| {
        let a = app.read(cx);
        assert!(a.terminal.is_none());
        assert_eq!(a.editor.key, "prompt");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn missing_selection_is_kept_until_a_listed_model_is_chosen(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |a, _, cx| {
        a.data.models = vec!["first".into(), "last".into()];
        a.data.model = "missing".into();
        a.go(crate::View::Model);
        a.focus_field("#combo/model");
        cx.notify();
    });
    cx.run_until_parked();
    for key in ["enter", "home", "escape"] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
    }
    cx.update(|_, cx| assert_eq!(app.read(cx).data.model, "missing"));
    for key in ["enter", "end", "home", "enter"] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
    }
    cx.update(|_, cx| assert_eq!(app.read(cx).data.model, "first"));
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn unavailable_model_controls_leave_the_tab_order_and_close_stale_choices(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |a, _, cx| {
        a.data.models.clear();
        a.go(crate::View::Model);
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert!(!a.fields.borrow().iter().any(|k| k == "#combo/model"));
        assert!(a.fields.borrow().iter().any(|k| k == "#combo/provider"));
        a.data.models.push("alpha".into());
        a.dispatch(
            crate::panels::op(crate::panels::Operation::Dropdown("model".into())),
            cx,
        );
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.panel.dropdown, "model");
        a.server_check = true;
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert!(a.panel.dropdown.is_empty());
        assert!(
            !a.fields
                .borrow()
                .iter()
                .any(|k| matches!(k.as_str(), "#combo/model" | "#combo/provider"))
        );
        a.dispatch(
            crate::panels::op(crate::panels::Operation::Dropdown("provider".into())),
            cx,
        );
        assert!(a.panel.dropdown.is_empty());
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn unread_replies_require_a_visible_conversation(cx: &mut TestAppContext) {
    use crate::View;
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.tab = Tab::Chats;
        a.dispatch(New(String::new()), cx);
        let key = a.data.current.clone();
        a.data.chats[0]
            .messages
            .push(Message::new("user", "Question".into()));
        a.jobs.insert(key.clone(), pending_turn());
        a.window_active = false;
        a.receive(&key, Event::Chunk("Reply".into(), String::new()));
        a.receive(&key, Event::End(Ok(())));
        a.read_visible_activity();
        assert!(
            a.profile
                .as_ref()
                .unwrap()
                .load()
                .unwrap()
                .chat()
                .unwrap()
                .unread
        );
        a.window_active = true;
        a.view = View::Activity;
        a.read_visible_activity();
        assert!(a.data.chat().unwrap().unread);
        a.view = View::Chat;
        a.modal = Some(Modal::Project);
        a.read_visible_activity();
        assert!(a.data.chat().unwrap().unread);
        a.modal = None;
        a.menu = true;
        a.panel.mobile = true;
        a.read_visible_activity();
        assert!(a.data.chat().unwrap().unread);
        a.menu = false;
        a.view = View::Workspace;
        a.panel.full = true;
        a.read_visible_activity();
        assert!(a.data.chat().unwrap().unread);
        a.panel.full = false;
        a.read_visible_activity();
        assert!(a.dirty);
        assert!(!a.data.chat().unwrap().unread);
        a.persist();
        assert!(
            !a.profile
                .as_ref()
                .unwrap()
                .load()
                .unwrap()
                .chat()
                .unwrap()
                .unread
        );
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn narrow_navigation_keeps_the_active_tab_and_restores_focus(cx: &mut TestAppContext) {
    use gpui::{px, size};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.simulate_resize(size(px(390.), px(748.)));
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.tab = Tab::Chats;
        a.dispatch(Menu, cx);
        assert!(a.menu && a.panel.mobile);
        assert_eq!(a.editor.key, "#area-tab/Chats");
    });
    for (key, tab) in [
        ("right", Tab::Agents),
        ("right", Tab::Code),
        ("home", Tab::Chats),
    ] {
        cx.run_until_parked();
        cx.simulate_keystrokes(key);
        app.update_in(cx, |a, _, _| {
            assert!(a.menu);
            assert_eq!(a.tab, tab);
            assert_eq!(a.editor.key, format!("#area-tab/{tab:?}"));
        });
    }
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        assert!(!a.menu);
        assert_eq!(a.editor.key, "#open-navigation");
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| assert!(a.menu));
    cx.simulate_resize(size(px(1180.), px(748.)));
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| assert!(!a.menu && !a.panel.mobile));
    cx.simulate_resize(size(px(390.), px(748.)));
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        assert!(!a.menu && a.panel.mobile);
        assert_eq!(a.editor.key, "#open-navigation");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn keyboard_and_pagination_reveal_only_the_newly_focused_navigation_row(cx: &mut TestAppContext) {
    use crate::panels::Operation::MoreEntries;
    use gpui::{point, px, size};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.simulate_resize(size(px(1180.), px(490.)));
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.data.projects.push(Project {
            id: "p".into(),
            name: "First".into(),
            ..Default::default()
        });
        for i in 0..24 {
            a.data.chats.push(Chat {
                id: format!("entry-{i}"),
                project: "p".into(),
                title: format!("Notes {i}"),
                updated: 1000,
                ..Default::default()
            });
        }
        for i in 0..20 {
            a.data.projects.push(Project {
                id: format!("folder-{i}"),
                name: format!("Folder {i}"),
                ..Default::default()
            });
        }
        a.tab = Tab::Chats;
        a.go(crate::View::Chat);
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.operation(MoreEntries(false, "p".into()), cx).unwrap();
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.editor.key, "#chat/entry-5");
        assert!(a.panel.nav_scroll.offset().y < px(0.));
        a.focus_field("#project/folder-19");
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert!(a.panel.nav_scroll.offset().y < px(-700.));
        a.panel.nav_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.panel.nav_scroll.offset().y, px(0.))
    });
    app.update_in(cx, |a, _, cx| {
        a.data.current = "entry-0".into();
        a.jobs.insert(a.data.current.clone(), pending_turn());
        a.operation(MoreEntries(false, "p".into()), cx).unwrap();
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.editor.key, "#chat-options/entry-15");
        assert!(a.fields.borrow().contains(&a.editor.key));
        assert!(!a.fields.borrow().iter().any(|k| k == "#chat/entry-15"));
        assert!(a.panel.nav_scroll.offset().y < px(0.));
        assert_eq!(a.data.current, "entry-0");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn numeric_keys_edit_only_the_current_form_and_round_trip_through_yaml(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |a, _, cx| {
        a.dispatch(Open(Modal::Agent, String::new()), cx);
        a.put("name", "Review");
        a.put("instructions", "Summarize a document.");
        a.put("delay", "0.125");
        a.focus_field("delay");
        cx.notify();
    });
    for (key, value) in [
        ("up", "0.126"),
        ("ctrl-z", "0.125"),
        ("down", "0.124"),
        ("ctrl-y", "0.124"),
    ] {
        cx.run_until_parked();
        cx.simulate_keystrokes(key);
        cx.update(|_, cx| assert_eq!(app.read(cx).get("delay"), value, "{key}"));
    }
    app.update_in(cx, |a, _, cx| {
        a.dispatch(TabYaml, cx);
        assert!(a.yaml, "{}", a.error);
        a.dispatch(TabYaml, cx);
        assert_eq!(a.get("delay"), "0.124");
        a.put("context_tokens", "");
        a.focus_field("context_tokens");
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("up down");
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.get("context_tokens"), "1024");
        a.dispatch(Close, cx);
        assert!(a.data.agents.is_empty());
    });
}
#[cfg(feature = "snapshots")]
#[gpui::test]
fn google_limits_and_availability_save_together_and_keep_the_tool_id(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |a, _, cx| {
        a.dispatch(ToolInfo("search".into()), cx);
        a.put("limit", "49");
        a.focus_field("limit");
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("up up");
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.get("limit"), "50");
        a.dispatch(Toggle("tool_availability".into()), cx);
        a.dispatch(Toggle("enabled".into()), cx);
        a.dispatch(Save, cx);
        assert!(a.modal.is_none(), "{}", a.error);
        assert!(!a.data.available("search"));
        a.dispatch(ToolInfo("search".into()), cx);
        assert_eq!(a.get("limit"), "50");
        assert!(a.yes("tool_availability") && !a.yes("enabled"));
        assert_eq!(a.data.tool_id("search"), "builtin-search-google");
        a.put("google_snippet", "1");
        a.focus_field("google_snippet");
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("down down");
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.get("google_snippet"), "0");
        a.dispatch(Toggle("enabled".into()), cx);
        a.dispatch(Save, cx);
        assert!(a.data.available("search"), "{}", a.error);
        a.dispatch(ToolInfo("search".into()), cx);
        assert_eq!(a.get("google_snippet"), "0");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn keyboard_tab_reveals_offscreen_form_fields_without_overriding_scroll(cx: &mut TestAppContext) {
    use gpui::{point, px, size};
    let (app, cx) = cx.add_window_view(Desktop::new);
    for width in [390., 1180.] {
        cx.simulate_resize(size(px(width), px(495.)));
        app.update_in(cx, |a, _, cx| {
            a.dispatch(ToolInfo("search".into()), cx);
            a.focus_field("google_help");
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        app.update_in(cx, |a, _, cx| {
            assert_eq!(a.editor.key, "google_snippet");
            assert!(a.panel.dialog_scroll.offset().y < px(0.));
            cx.notify();
        });
        cx.run_until_parked();
        app.update_in(cx, |a, _, cx| {
            let scroll = &a.panel.dialog_scroll;
            let field = a.editor.scroll.bounds();
            assert!(
                scroll.bounds().top() <= field.top() && field.bottom() <= scroll.bounds().bottom(),
                "{field:?} {:?}",
                scroll.bounds()
            );
            scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("down");
        app.update_in(cx, |a, _, cx| {
            assert_eq!(a.panel.dialog_scroll.offset().y, px(0.));
            a.dispatch(Close, cx);
        });
    }
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn only_unchanged_legacy_agents_can_keep_zero_context_limits(cx: &mut TestAppContext) {
    let window = cx.add_window(Desktop::new);
    window
        .update(cx, |d, _, cx| {
            d.dispatch(Open(Modal::Agent, String::new()), cx);
            d.put("name", "Review");
            d.put("instructions", "Review changes.");
            assert_eq!(d.get("record_limit"), "8000");
            for invalid in ["0", "127", "128001"] {
                d.put("record_limit", invalid);
                assert!(d.save(cx).unwrap_err().contains("token limit"));
                assert!(d.data.agents.is_empty());
            }
            d.put("record_limit", "128");
            d.dispatch(TabYaml, cx);
            let yaml = d.get("yaml").to_owned();
            assert!(yaml.contains("record_limit: 128"));
            d.put("yaml", yaml.replace("record_limit: 128", "record_limit: 0"));
            assert!(d.save(cx).unwrap_err().contains("token limit"));
            d.put("yaml", yaml);
            d.save(cx).unwrap();
            let id = d.data.agents[0].id.clone();
            d.load_access(id.clone());
            d.put("access_record_limit", "0");
            assert!(d.save_access().unwrap_err().contains("token limit"));
            assert_eq!(d.data.agents[0].settings.policy.record_limit, 128);
            d.data.agents[0].settings.policy.record_limit = 0;
            d.load_access(id.clone());
            d.save_access().unwrap();
            assert_eq!(d.data.agents[0].settings.policy.record_limit, 0);
            d.put("access_record_limit", "128000");
            d.save_access().unwrap();
            d.dispatch(Open(Modal::Agent, id), cx);
            assert_eq!(d.get("record_limit"), "128000");
            d.put("record_limit", "0");
            assert!(d.save(cx).unwrap_err().contains("token limit"));
            assert_eq!(d.data.agents[0].settings.policy.record_limit, 128000);
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn tab_follows_the_message_dictation_and_submit_order(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |a, _, cx| {
        a.data.new_chat(String::new(), String::new());
        a.data.model = "test".into();
        a.commit_input("prompt", "Unsent".into()).unwrap();
        a.focus_field("prompt");
        cx.notify();
    });
    cx.run_until_parked();
    for (key, field) in [
        #[cfg(target_os = "macos")]
        ("tab", "#composer/dictate"),
        ("tab", "#composer/send"),
        #[cfg(target_os = "macos")]
        ("shift-tab", "#composer/dictate"),
        ("shift-tab", "prompt"),
    ] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        cx.update(|_, cx| assert_eq!(app.read(cx).editor.key, field));
    }
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.get("prompt"), "Unsent");
        assert!(a.jobs.is_empty());
        a.jobs.insert(a.data.current.clone(), pending_turn());
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes(if cfg!(target_os = "macos") { "tab tab" } else { "tab" });
    cx.update(|_, cx| assert_eq!(app.read(cx).editor.key, "#composer/stop"));
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn older_run_focus_follows_the_record_across_navigation_and_insertions(cx: &mut TestAppContext) {
    use crate::panels::{Operation::*, op};
    use gpui::{px, size};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.simulate_resize(size(px(390.), px(680.)));
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.data.agents.push(
            Agent {
                id: "a".into(),
                name: "Review".into(),
                ..Default::default()
            }
            .into(),
        );
        for i in 0..56 {
            a.data.chats.push(Chat {
                id: format!("job-{i}"),
                agent: if i == 2 { "b" } else { "a" }.into(),
                archived: i == 4,
                updated: 1000 - i,
                ..Default::default()
            });
        }
        a.dispatch(op(AgentPage("a".into())), cx);
        a.dispatch(op(AgentHistory("a".into())), cx);
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        let a = app.read(cx);
        assert_eq!(a.editor.key, "#run-history/job-26");
        assert!(a.panel.page_scroll.offset().y < px(0.));
    });
    cx.simulate_keystrokes("enter");
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.data.current, "job-26");
        a.data.chats.insert(
            0,
            Chat {
                id: "new".into(),
                agent: "a".into(),
                updated: 2000,
                ..Default::default()
            },
        );
        a.dispatch(Close, cx);
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.editor.key, "#run-history/job-26");
        assert!(a.fields.borrow().contains(&a.editor.key));
        a.dispatch(Close, cx);
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        let a = app.read(cx);
        assert_eq!(a.editor.key, "#agent-list/a");
        assert!(a.fields.borrow().contains(&a.editor.key));
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn copying_run_results_rejects_a_stale_tab_or_run(cx: &mut TestAppContext) {
    use crate::panels::{Layer, show};
    use gpui::ClipboardItem;
    cx.add_window(Desktop::new).update(cx,|d,_,cx|{
        d.data.new_chat(String::new(),"owner".into());
        let id=d.data.current.clone();
        d.data.chats[0].events=vec![
            json!({"request":{"model":"past","messages":["question"]},"scope":"agent","agent":"owner"}),
            json!({"response":"answer"}),
            json!({"designReview":{"stage":"layout","status":"failed","attempt":1}})
        ];
        d.dispatch(show(Layer::Inspect,&id),cx);
        d.dispatch(Choose("ext_tab".into(),"request".into()),cx);
        cx.write_to_clipboard(ClipboardItem::new_string("unchanged".into()));
        assert!(d.action(CopyRunSide("other".into(),"request".into()),cx).is_err());
        assert!(d.action(CopyRunSide(id.clone(),"response".into()),cx).is_err());
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(),"unchanged");
        d.dispatch(CopyRunSide(id.clone(),"request".into()),cx);
        let text=cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(text.contains("question") && !text.contains("answer") && !text.contains("designReview"));
        for k in ["ext_harness","ext_exchange/request/0","ext_payload/0/request","ext_kind","ext_query"] {
            d.put(k,"true");
        }
        d.dispatch(Choose("ext_tab".into(),"response".into()),cx);
        for k in ["ext_harness","ext_exchange/request/0","ext_payload/0/request","ext_kind","ext_query"] {
            assert!(d.get(k).is_empty());
        }
        d.dispatch(CopyRunSide(id,"response".into()),cx);
        let text=cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(!text.contains("question") && text.contains("answer") && text.contains("designReview"));
    }).unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn startup_retry_reopens_the_same_workspace_after_unlock(cx: &mut TestAppContext) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().to_path_buf();
    let (owner, mut saved) = Profile::open(root.clone()).unwrap();
    saved.new_chat(String::new(), String::new());
    saved.chats[0].draft = "Preserved draft".into();
    owner.save(&saved).unwrap();
    let initial = fs::read(root.join("workspace.json")).unwrap();
    let path = root.clone();
    let (app, cx) = cx.add_window_view(move |w, cx| {
        Desktop::from_profile(path.clone(), Profile::open(path), w, cx)
    });
    cx.run_until_parked();
    app.update_in(cx, |a, w, cx| {
        assert!(a.blocked && a.profile.is_none());
        assert!(a.error.contains("already open"));
        a.retry_open(w, cx);
        a.retry_open(w, cx);
        assert!(a.retry_root.is_none());
    });
    cx.run_until_parked();
    cx.update(|_, cx| {
        let a = app.read(cx);
        assert!(a.blocked && a.profile.is_none() && a.retry_root.as_ref() == Some(&root));
        assert!(a.jobs.is_empty() && a.share.is_none());
        assert!(a.close_observer.is_none());
    });
    assert_eq!(fs::read(root.join("workspace.json")).unwrap(), initial);
    drop(owner);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update_in(cx, |a, w, cx| {
        assert!(!a.blocked, "{}", a.error);
        assert!(a.retry_root.is_none());
        assert_eq!(a.get("prompt"), "Preserved draft");
        assert_eq!(a.data.current, saved.current);
        assert_eq!(
            a.profile.as_ref().unwrap().dir,
            root.canonicalize().unwrap()
        );
        a.retry_open(w, cx);
        assert!(!a.blocked);
        assert!(a.close_observer.is_some());
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn closing_chat_actions_keeps_keyboard_focus_on_an_available_control(cx: &mut TestAppContext) {
    use gpui::{px, size};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.simulate_resize(size(px(1180.), px(748.)));
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.tab = Tab::Chats;
        for id in ["start", "dest"] {
            a.data.projects.push(Project {
                id: id.into(),
                name: id.into(),
                ..Default::default()
            });
        }
        for i in 0..5 {
            a.data.chats.push(Chat {
                id: format!("other-{i}"),
                project: "dest".into(),
                title: "Same name".into(),
                ..Default::default()
            });
        }
        a.dispatch(New("start".into()), cx);
        a.commit_input("prompt", "unfinished".into()).unwrap();
        let id = a.data.current.clone();
        a.dispatch(RenameChat(id), cx);
        a.put("name", "Updated");
        a.dispatch(Save, cx);
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        let id = a.data.current.clone();
        assert_eq!(a.editor.key, format!("#chat-title/{id}"));
        assert!(a.fields.borrow().contains(&a.editor.key));
        a.dispatch(Open(Modal::Chat, id), cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.editor.key, format!("#chat-options/{}", a.data.current));
        assert!(a.fields.borrow().contains(&a.editor.key));
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.modal, Some(Modal::Chat));
        a.put("destination", "dest");
        a.dispatch(Save, cx);
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.editor.key, "#row-menu/project/dest");
        assert!(a.fields.borrow().contains(&a.editor.key));
        assert_eq!(a.data.chat().unwrap().title, "Updated");
        assert!(a.get("prompt").is_empty());
        assert_eq!(
            a.data.ext.moved_drafts[&a.data.current]["start"],
            "unfinished"
        );
    });
    cx.simulate_resize(size(px(390.), px(748.)));
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.dispatch(Menu, cx);
        a.dispatch(Open(Modal::Chat, "other-1".into()), cx);
        a.dispatch(Close, cx);
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert!(a.menu && a.panel.mobile);
        assert_eq!(a.editor.key, "#chat-options/other-1");
        assert!(a.fields.borrow().contains(&a.editor.key));
        a.dispatch(Open(Modal::Chat, "other-1".into()), cx);
        a.dispatch(Remove, cx);
        a.dispatch(Remove, cx);
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        assert!(a.menu);
        assert_eq!(a.editor.key, "#row-menu/project/dest");
        assert!(a.fields.borrow().contains(&a.editor.key));
        assert!(!a.data.chats.iter().any(|c| c.id == "other-1"));
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn project_grant_limit_keeps_saved_tools_and_allows_legacy_reductions(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation::Commit, op, show};
    cx.add_window(Desktop::new)
        .update(cx, |a, _, cx| {
            a.data = Store::default();
            let old = (0..17).map(|i| format!("legacy-{i}")).collect::<Vec<_>>();
            a.data.projects.push(Project {
                id: "project".into(),
                name: "Example".into(),
                tools: old.clone(),
                ..Default::default()
            });
            a.dispatch(Open(Modal::Project, "project".into()), cx);
            a.put("name", "Renamed");
            a.dispatch(Save, cx);
            assert!(a.error.is_empty(), "{}", a.error);
            assert_eq!(a.data.projects[0].tools, old);
            a.dispatch(Open(Modal::Project, "project".into()), cx);
            a.dispatch(Toggle("tool/legacy-16".into()), cx);
            a.dispatch(Toggle("tool/search".into()), cx);
            assert!(!a.error.is_empty() && !a.yes("tool/search"));
            a.put("context", "Keep draft");
            a.dispatch(show(Layer::Script, ""), cx);
            a.put("ext_name", "Local formatter");
            a.put("ext_description", "Format text");
            a.put("ext_command", std::env::current_exe().unwrap().display().to_string());
            a.dispatch(op(Commit), cx);
            assert!(a.error.contains("Tool saved"), "{}", a.error);
            assert_eq!(a.data.ext.catalog.last().unwrap().name, "Local formatter");
            assert_eq!(a.get("context"), "Keep draft");
            assert_eq!(a.selected("tool/").len(), 16);
            a.put("tool/search", "true");
            assert!(a.save(cx).is_err());
            assert_eq!(a.data.projects[0].tools, old);
            a.dispatch(Toggle("tool/legacy-0".into()), cx);
            a.dispatch(Save, cx);
            assert!(a.error.is_empty(), "{}", a.error);
            let p = &a.data.projects[0];
            assert_eq!(p.tools.len(), 16);
            assert_eq!(p.tools.last().unwrap(), "search");
            assert_eq!(p.context, "Keep draft");
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn closing_reflection_cancels_its_request_and_restores_code(cx: &mut TestAppContext) {
    use crate::panels::{Operation::CloseReflection, op};
    let root = tempfile::tempdir().unwrap();
    let src = root.path().join("src/desktop");
    fs::create_dir_all(&src).unwrap();
    for name in ["main.rs", "store.rs"] {
        fs::write(src.join(name), "sample").unwrap();
    }
    fs::write(root.path().join("Cargo.toml"), "").unwrap();
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.tab = Tab::Code;
        a.data.projects.push(Project {
            id: "work".into(),
            code: true,
            ..Default::default()
        });
        a.data.new_chat("work".into(), String::new());
        let original = a.data.current.clone();
        a.data.chats[0].draft = "Draft text".into();
        a.jobs.insert(original.clone(), pending_turn());
        assert!(a.open_reflection(root.path().into()).is_err());
        a.jobs.clear();
        a.open_reflection(root.path().into()).unwrap();
        assert_eq!(a.source_folder().unwrap(), src.canonicalize().unwrap());
        fs::write(src.join("review.rs"),"mod detail;").unwrap();
        fs::create_dir(src.join("review")).unwrap();
        fs::create_dir(src.join("unrelated")).unwrap();
        fs::write(src.join("review/detail.rs"),"old").unwrap();
        fs::write(src.join("review/private.md"),"private").unwrap();
        fs::write(src.join("unrelated/other.rs"),"private").unwrap();
        #[cfg(unix)] {
            std::os::unix::fs::symlink(src.join("main.rs"),src.join("review/link.rs")).unwrap();
            fs::hard_link(src.join("review/private.md"),src.join("review/hard.rs")).unwrap();
        }
        let scope=a.data.scoped(a.data.chat().unwrap()).unwrap();
        let folders=a.data.folders(&scope);
        let call=|action:&serde_json::Value|engine::tool(&scope,&folders,action,"");
        let list=call(&json!({"tool":"list_files","connection":crate::REFLECTION,"path":"review"})).unwrap().0;
        assert!(list.to_string().contains("detail.rs")&&!list.to_string().contains("private.md"));
        for invalid in ["unrelated/other.rs","review/link.rs","review/hard.rs","review/../main.rs","review/private.md","review//detail.rs"] {
            assert!(call(&json!({"tool":"read_file","connection":crate::REFLECTION,"path":invalid})).is_err());
        }
        let act=json!({"tool":"code","connection":crate::REFLECTION,"action":"patch","path":"review/detail.rs","version":engine::version("old"),"find":"old","replace":"new"});
        let receipt=call(&act).unwrap().0;
        a.data.chats.iter_mut().find(|c|c.id==a.data.current).unwrap().events.push(json!({"action":act,"result":receipt}));
        a.operation(crate::Operation::Review(0),cx).unwrap();
        assert_eq!(fs::read_to_string(src.join("review/detail.rs")).unwrap(),"old");
        a.action(Write,cx).unwrap();
        assert_eq!(fs::read_to_string(src.join("review/detail.rs")).unwrap(),"new");
        assert_eq!(a.data.chat().unwrap().edits.len(),1);
        let owner = a.data.current.clone();
        a.jobs.insert(owner.clone(), pending_turn());
        a.jobs.insert("other".into(), pending_turn());
        a.dispatch(op(CloseReflection), cx);
        assert!(
            a.jobs[&owner]
                .stop
                .load(std::sync::atomic::Ordering::Acquire)
        );
        assert!(
            !a.jobs["other"]
                .stop
                .load(std::sync::atomic::Ordering::Acquire)
        );
        assert_eq!(a.tab, Tab::Code);
        assert_eq!(a.data.current, original);
        assert_eq!(a.get("prompt"), "Draft text");
        assert!(a.source_folder().is_err() && a.data.reflection.is_none());
        a.jobs.clear();
        a.open_reflection(root.path().into()).unwrap();
    });
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.tab, Tab::Code);
        assert_eq!(a.data.project, "work");
        assert_eq!(a.get("prompt"), "Draft text");
        assert!(a.data.reflection.is_none());
        a.open_reflection(root.path().into()).unwrap();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert!(a.data.reflection.is_none());
        assert_eq!(a.tab, Tab::Code);
        assert_eq!(a.get("prompt"), "Draft text");
        a.open_reflection(root.path().into()).unwrap();
        a.dispatch(Go(crate::View::Settings), cx);
        assert_eq!(a.view, crate::View::Settings);
        assert!(a.data.reflection.is_none());
        a.dispatch(Close, cx);
        assert_eq!(a.data.project, "work");
        a.open_reflection(root.path().into()).unwrap();
        a.dispatch(New(a.data.project.clone()), cx);
        assert!(a.data.reflection.is_none());
        assert_eq!(a.tab, Tab::Code);
        assert_eq!(a.data.project, "work");
        assert!(a.get("prompt").is_empty());
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn keyboard_reveals_mail_results_and_leaves_manual_scroll_alone(cx: &mut TestAppContext) {
    use crate::panels::{Layer, show};
    use gpui::{point, px, size};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.simulate_resize(size(px(390.), px(748.)));
    app.update_in(cx,|a,_,cx|{
        a.data.projects.push(Project{id:"project".into(),name:"Example".into(),..Default::default()});
        a.go(crate::View::Connections);
        a.put("project_account","project");
        a.data.ext.mail.push(crate::capabilities::Account{id:"box".into(),project:"project".into(),provider:"Gmail".into(),..Default::default()});
        a.dispatch(show(Layer::Inbox,"box"),cx);
        let messages=(0..20).map(|i|json!({"id":format!("m{i}"),"subject":format!("Message {i}"),"from":"team@example.org"})).collect::<Vec<_>>();
        a.panel.list=json!({"messages":messages,"folder":"INBOX","query":""});
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.focus_field("#inbox-message/19");
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert!(a.panel.inbox_scroll.offset().y < px(0.));
        a.panel.inbox_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.panel.inbox_scroll.offset().y, px(0.))
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn imap_server_suggestions_accept_only_provider_hosts_and_clear_password_on_change(
    cx: &mut TestAppContext,
) {
    use gpui::EntityInputHandler;
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.projects.push(Project {
            id: "p".into(),
            name: "Studio".into(),
            ..Default::default()
        });
        a.go(crate::View::Connections);
        a.put("project_account", "p");
        a.open_mail_settings("Zoho", "").unwrap();
        a.put("password", "temporary");
        a.focus_field("ext_host");
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, w, cx| {
        let n = a.get("ext_host").len();
        a.replace_text_in_range(Some(0..n), "ZOHO.CA", w, cx);
        assert!(a.get("password").is_empty());
    });
    cx.run_until_parked();
    for key in ["down", "enter"] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
    }
    app.update_in(cx, |a, w, cx| {
        assert_eq!(
            a.mail_account("Zoho", "p".into()).unwrap().host,
            "imappro.zoho.ca"
        );
        let n = a.get("ext_host").len();
        a.replace_text_in_range(Some(0..n), "unrelated.example.org", w, cx);
        assert!(a.mail_account("Zoho", "p".into()).is_err());
        assert!(a.panel.sign_in.is_none());
    });
}

// A moved chat can return to its old project after a restart. Neither project's
// unsent text belongs in the other one's composer or chat file.
#[test]
fn moved_chat_restores_only_its_destination_draft_after_restart() {
    use crate::navigation::Target;
    let root = tempfile::tempdir().unwrap();
    let (profile, mut s) = Profile::open(root.path().to_owned()).unwrap();
    for name in ["one", "two"] {
        s.projects.push(Project {
            id: name.into(),
            name: name.into(),
            ..Default::default()
        });
    }
    s.new_chat("one".into(), String::new());
    let chat = s.current.clone();
    let copy = profile
        .code_folder(&chat)
        .unwrap()
        .join(".backbone/chat.json");
    let target = |project: &str| Target {
        project: project.into(),
        anchor: None,
        after: true,
    };
    s.chats[0].draft = "first draft".into();
    assert!(s.move_chat(&chat, &target("missing")).is_err());
    s.move_chat(&chat, &target("one")).unwrap();
    assert_eq!(s.chat().unwrap().draft, "first draft");
    s.move_chat(&chat, &target("two")).unwrap();
    assert!(s.chat().unwrap().draft.is_empty());
    s.chats[0].draft = "second draft".into();
    profile.save(&s).unwrap();
    drop(profile);
    let text = fs::read_to_string(&copy).unwrap();
    assert!(text.contains("second draft") && !text.contains("first draft"));
    let (_profile, mut s) = Profile::open(root.path().to_owned()).unwrap();
    s.move_chat(&chat, &target("one")).unwrap();
    assert_eq!(s.chat().unwrap().draft, "first draft");
    s.chats[0].draft.clear();
    s.move_chat(&chat, &target("two")).unwrap();
    assert_eq!(s.chat().unwrap().draft, "second draft");
    assert!(s.ext.moved_drafts.is_empty());
    s.move_chat(&chat, &target("one")).unwrap();
    assert!(s.chat().unwrap().draft.is_empty());
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn moving_current_chat_updates_composer_from_actions_and_drag(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        for name in ["one", "two"] {
            a.data.projects.push(Project {
                id: name.into(),
                name: name.into(),
                ..Default::default()
            });
        }
        a.dispatch(New("one".into()), cx);
        let chat = a.data.current.clone();
        a.commit_input("prompt", "first draft".into()).unwrap();
        a.open(Modal::Chat, chat.clone());
        a.put("destination", "two");
        a.dispatch(Save, cx);
        assert_eq!(a.data.project, "two");
        assert!(a.get("prompt").is_empty());
        a.commit_input("prompt", "second draft".into()).unwrap();
        let target = |project: &str| crate::navigation::Target {
            project: project.into(),
            anchor: None,
            after: true,
        };
        a.relocate(&chat, &target("one")).unwrap();
        assert_eq!(a.get("prompt"), "first draft");
        a.relocate(&chat, &target("two")).unwrap();
        assert_eq!(a.get("prompt"), "second draft");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn workspace_keyboard_toggles_keep_focus_on_live_controls(cx: &mut TestAppContext) {
    use crate::View;
    use gpui::{px, size};
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.dispatch(New(String::new()), cx);
        a.commit_input("prompt", "unsent".into()).unwrap();
    });
    for width in [1180., 390.] {
        cx.simulate_resize(size(px(width), px(748.)));
        cx.run_until_parked();
        for (key, press, view, full) in [
            ("#workspace-toggle", "enter", View::Workspace, false),
            ("#workspace-code", "space", View::Files, false),
            ("#workspace-web", "enter", View::Workspace, false),
            ("#workspace-size", "enter", View::Workspace, true),
            ("#workspace-size", "space", View::Workspace, false),
            ("#workspace-close", "enter", View::Chat, false),
        ] {
            app.update_in(cx, |a, _, cx| {
                assert!(
                    a.fields.borrow().iter().any(|k| k == key),
                    "{key} at {width}"
                );
                a.focus_field(key);
                cx.notify();
            });
            cx.run_until_parked();
            cx.simulate_keystrokes(press);
            cx.run_until_parked();
            app.update_in(cx, |a, _, _| {
                assert_eq!(a.view, view, "{key} at {width}: {}", a.error);
                assert_eq!(a.panel.full, full);
                assert_eq!(
                    a.editor.key,
                    if key == "#workspace-close" {
                        "#workspace-toggle"
                    } else {
                        key
                    }
                );
                assert!(a.fields.borrow().contains(&a.editor.key));
                assert_eq!(a.get("prompt"), "unsent");
            });
        }
    }
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn cost_rates_accept_a_typed_model_and_follow_the_reviewed_run(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.data.agents.push(
            Agent {
                id: "demo".into(),
                name: "Demo".into(),
                ..Default::default()
            }
            .into(),
        );
        a.data.model = "selected".into();
        a.data.models = vec!["selected".into()];
        a.dispatch(Go(crate::View::Evals), cx);
        a.load_eval("demo".into());
        a.put("eval_tab", "Costs");
        a.focus_field("eval_model");
        a.commit_input("eval_model", "offline-example".into())
            .unwrap();
        assert_eq!(a.panel.dropdown, "eval_model");
        a.put("eval_cost0", "1.25");
        a.put("eval_cost1", "2");
        a.put("eval_cost2", "10000000");
        assert!(a.evaluation("rate", cx).is_err());
        assert!(!a.rate_models().contains(&"offline-example".into()));
        a.put("eval_cost2", "3");
        a.evaluation("rate", cx).unwrap();
        assert!(a.rate_models().contains(&"offline-example".into()));
        a.commit_input("eval_model", "selected".into()).unwrap();
        assert_eq!(a.get("eval_cost0"), "0");
        a.commit_input("eval_model", "🌱".repeat(101)).unwrap();
        assert!(a.evaluation("rate", cx).is_err());
        a.data.chats.push(Chat {
            id: "saved".into(),
            agent: "demo".into(),
            messages: vec![Message::new("assistant", "Result".into())],
            events: vec![json!({"request":{"model":"offline-example"}})],
            ..Default::default()
        });
        a.load_review("saved".into());
        assert_eq!(a.get("eval_model"), "offline-example");
        assert_eq!(a.get("eval_cost0"), "1.25");
        assert_eq!(a.get("eval_cost2"), "3");
        a.put("eval_cost2", "9");
        a.load_review("saved".into());
        assert_eq!(a.get("eval_cost2"), "3");
        assert_eq!(a.data.model, "selected");
        assert!(a.jobs.is_empty());
    });
}

#[test]
fn delivered_goal_is_local_and_bound_to_the_original_answer_and_project() {
    let mut s = Store::default();
    for id in ["one", "two"] {
        s.projects.push(Project {
            id: id.into(),
            name: id.into(),
            ..Default::default()
        });
    }
    let mut a = Agent::default();
    a.policy.delivery_project = "one".into();
    s.new_chat(String::new(), a.id.clone());
    s.agents.push(a.into());
    let c = &mut s.chats[0];
    let run = c.id.clone();
    c.messages
        .push(Message::new("user", "Private instructions".into()));
    c.messages
        .push(Message::new("assistant", "Public result".into()));
    c.checkpoint.goal = "Private threshold".into();
    c.checkpoint.first_event = 1;
    c.events = vec![
        json!({"goalAssessment":{"met":false,"reason":"Earlier turn."}}),
        json!({"scope":"agent","agent":c.agent,"request":{"model":"example"}}),
        json!({"goalAssessment":{"met":true,"reason":"Private verdict."}}),
        json!({"agent":"another","goalAssessment":{"met":false,"reason":"Other agent."}}),
    ];
    c.messages[1].incomplete = true;
    s.deliver_run(&run, "one");
    assert_eq!(s.chats.len(), 1);
    s.chats[0].messages[1].incomplete = false;
    s.chats[0].messages[1].saved_error = "Stopped".into();
    s.deliver_run(&run, "one");
    assert_eq!(s.chats.len(), 1);
    s.chats[0].messages[1].saved_error.clear();
    s.deliver_run(&run, "one");
    let mut s: Store = serde_json::from_value(serde_json::to_value(s).unwrap()).unwrap();
    s.chats[1].checkpoint.goal = "Later prompt".into();
    s.chats[1]
        .events
        .push(json!({"goalAssessment":{"met":false,"reason":"Follow-up."}}));
    let c = &s.chats[0];
    let goal = s.delivery_goal(c).unwrap();
    assert_eq!(goal.threshold, "Private threshold");
    assert_eq!(goal.assessment, "Goal assessment: Met. Private verdict.");
    assert!(!serde_json::to_string(c).unwrap().contains("Private"));
    assert!(!s.request(c).unwrap().to_string().contains("Private"));
    let mut edited = c.clone();
    edited.messages[1].content = "Different".into();
    assert!(s.delivery_goal(&edited).is_none());
    s.chats[1].archived = true;
    assert!(s.delivery_goal(&s.chats[0]).is_none());
    s.chats[1].archived = false;
    s.agents[0].settings.policy.delivery_project.clear();
    assert!(s.delivery_goal(&s.chats[0]).is_none());
    s.agents[0].settings.policy.delivery_project = "one".into();
    assert!(s.delivery_goal(&s.chats[0]).is_some());
    s.chats[0].move_to("two");
    assert!(s.delivery_goal(&s.chats[0]).is_none());
    s.chats[0].move_to("one");
    assert!(s.delivery_goal(&s.chats[0]).is_none());
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn copy_response_checks_the_original_chat_and_turn(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.data.new_chat(String::new(), String::new());
        let id = a.data.current.clone();
        let msg = Message {
            role: "assistant".into(),
            content: "Answer".into(),
            time: 42,
            reasoning: "Private".into(),
            ..Default::default()
        };
        a.data.chats[0].messages.push(msg.clone());
        cx.write_to_clipboard(gpui::ClipboardItem::new_string("Previous".into()));
        assert!(a.action(CopyMessage(id.clone(), 0, 41), cx).is_err());
        assert!(a.panel.copied_response.is_none());
        assert_eq!(
            cx.read_from_clipboard().unwrap().text().unwrap(),
            "Previous"
        );
        a.action(CopyMessage(id.clone(), 0, 42), cx).unwrap();
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "Answer");
        let until = a.panel.copied_response.as_ref().unwrap().3;
        a.data.new_chat(String::new(), String::new());
        a.data.chats[0].messages.push(Message {
            content: "Another answer".into(),
            ..msg
        });
        assert!(a.action(CopyMessage(id, 0, 42), cx).is_err());
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "Answer");
        assert!(!a.expire_copy_notice(until - std::time::Duration::from_millis(1)));
        assert!(a.expire_copy_notice(until));
        assert!(a.panel.copied_response.is_none());
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn reading_keys_scroll_the_transcript_and_keep_the_reader_position_in_split_view(
    cx: &mut TestAppContext,
) {
    use gpui::{px, size};
    for width in [1180., 390.] {
        let (app, cx) = cx.add_window_view(Desktop::new);
        cx.simulate_resize(size(px(width), px(748.)));
        app.update_in(cx, |a, _, cx| {
            a.data = Store::default();
            a.data.new_chat(String::new(), String::new());
            a.data.chats[0]
                .messages
                .push(Message::new("assistant", "A long paragraph. ".repeat(1600)));
            a.dispatch(ToggleWorkspace, cx);
            a.focus_field("#reading");
            cx.notify();
        });
        cx.run_until_parked();
        let offset =
            |cx: &mut gpui::VisualTestContext| cx.update(|_, cx| app.read(cx).history.offset().y);
        // The scrollbar reserves its gutter on the next layout, rewrapping the transcript.
        app.update_in(cx, |_, _, cx| cx.notify());
        cx.run_until_parked();
        let bottom = offset(cx);
        assert!(bottom < px(-600.), "bottom at {width} is {bottom:?}");
        cx.simulate_keystrokes("pageup");
        cx.run_until_parked();
        let up = offset(cx);
        assert!(up > bottom, "Page Up at {width}: {bottom:?} to {up:?}");
        app.update_in(cx, |a, _, cx| {
            assert!(!a.following_reply());
            a.data.chats[0]
                .messages
                .push(Message::new("assistant", "Later text.".repeat(60)));
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(offset(cx), up);
        cx.simulate_keystrokes("home down");
        cx.run_until_parked();
        assert_eq!(offset(cx), px(-36.));
        cx.simulate_keystrokes("space");
        cx.run_until_parked();
        assert!(offset(cx) < px(-36.));
        cx.simulate_keystrokes("shift-space up");
        cx.run_until_parked();
        assert_eq!(offset(cx), px(0.));
        cx.simulate_keystrokes("end");
        cx.run_until_parked();
        cx.update(|_, cx| assert!(app.read(cx).following_reply()));
    }
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn a_wide_touch_screen_keeps_actions_available_after_using_a_keyboard(cx: &mut TestAppContext) {
    use gpui::{TouchEvent, TouchPhase, point, px, size};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.simulate_resize(size(px(1180.), px(748.)));
    cx.run_until_parked();
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        cx.simulate_event(TouchEvent {
            phase,
            position: point(px(391.), px(84.)),
            ..Default::default()
        });
        cx.run_until_parked();
    }
    cx.simulate_keystrokes("tab");
    cx.run_until_parked();
    cx.update(|_, cx| {
        let a = app.read(cx);
        assert!(!a.panel.mobile);
        assert!(a.panel.touch_seen && a.panel.show_actions());
        assert!(a.panel.keyboard_focus);
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn new_chat_model_setup_focuses_the_correct_step_without_downloading(cx: &mut TestAppContext) {
    use crate::panels::Layer;
    use gpui::{px, size};
    for width in [390., 1180.] {
        let (app, cx) = cx.add_window_view(Desktop::new);
        cx.simulate_resize(size(px(width), px(748.)));
        app.update_in(cx, |a, _, cx| {
            a.data = Store::default();
            a.data.server = "http://localhost:11434".into();
            let ticket = a.health.begin(&a.data.server);
            let _ = a
                .health
                .complete(&mut a.data, ticket, Err("Offline".into()), false);
            a.dispatch(SetupModel, cx);
        });
        cx.run_until_parked();
        app.update_in(cx, |a, _, cx| {
            assert_eq!(a.view, crate::View::Model);
            assert!(a.yes("server_expanded"));
            assert_eq!(a.editor.key, "server");
            assert!(a.fields.borrow().contains(&"server".to_owned()));
            assert!(a.panel.overlay.is_none());
            assert!(!a.fields.borrow().contains(&"key".to_owned()));
            a.dispatch(Toggle("server_key_expanded".into()), cx);
        });
        cx.run_until_parked();
        app.update_in(cx, |a, _, cx| {
            assert!(a.fields.borrow().contains(&"key".to_owned()));
            a.put("key", "temporary");
            a.put("server", "http://localhost:11435");
            assert!(a.get("key").is_empty());
            a.put("key", "temporary");
            a.dispatch(Toggle("server_key_expanded".into()), cx);
            assert!(!a.yes("server_key_expanded"));
            assert!(a.get("key").is_empty());
            a.dispatch(Toggle("server_key_expanded".into()), cx);
            a.put("key", "temporary");
            a.dispatch(Toggle("server_expanded".into()), cx);
            assert!(!a.yes("server_key_expanded"));
            assert!(a.get("key").is_empty());
            a.go(crate::View::Chat);
            let ticket = a.health.begin(&a.data.server);
            a.health
                .complete(&mut a.data, ticket, Ok(vec![]), false)
                .unwrap();
            a.dispatch(SetupModel, cx);
        });
        cx.run_until_parked();
        app.update_in(cx, |a, _, cx| {
            assert_eq!(a.panel.overlay, Some(Layer::Model));
            assert_eq!(a.editor.key, "ext_name");
            assert!(a.panel.download.is_none());
            a.dispatch(Close, cx);
            assert_eq!(a.view, crate::View::Model);
            a.go(crate::View::Chat);
            a.data.server = "http://127.0.0.1:8511/v1".into();
            let ticket = a.health.begin(&a.data.server);
            a.health
                .complete(&mut a.data, ticket, Ok(vec![]), false)
                .unwrap();
            a.dispatch(SetupModel, cx);
            assert_eq!(a.editor.key, "#combo/provider");
            assert!(a.panel.overlay.is_none() && a.panel.download.is_none() && a.jobs.is_empty());
        });
    }
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn empty_ollama_server_accepts_setup_but_never_supplies_a_model(cx: &mut TestAppContext) {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let responder = std::thread::spawn(move || {
        for reply in [
            json!({"models":[]}),
            json!({"models":[{"name":"test:cloud"}]}),
            json!({"models":[{}]}),
        ] {
            let (mut peer, _) = listener.accept().unwrap();
            let mut request = BufReader::new(&mut peer).lines().map(|line| line.unwrap());
            assert_eq!(request.next().unwrap(), "GET /api/tags HTTP/1.1");
            assert!(request.any(|line| line.is_empty()));
            let body = reply.to_string();
            write!(
                peer,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
        }
    });
    let names = engine::list_models(&server, None, true).unwrap();
    assert!(names.is_empty());
    for _ in 0..2 {
        assert!(engine::list_models(&server, None, true).is_err());
    }
    responder.join().unwrap();
    cx.add_window(Desktop::new)
        .update(cx, |a, _, cx| {
            a.data.server = "http://localhost:11333".into();
            a.data.model = "old".into();
            a.data.models = vec!["old".into()];
            a.data.ext.inference.routine = "small".into();
            a.go(crate::View::Model);
            a.receive("", Event::Models(server.clone(), names));
            assert!(a.error.is_empty(), "{}", a.error);
            assert!(a.model_online() && a.data.models.is_empty() && a.data.model.is_empty());
            assert!(a.data.ext.inference.routine.is_empty());
            assert_eq!(a.pull_server().unwrap(), server);
            let mut restored: Store =
                serde_json::from_value(serde_json::to_value(&a.data).unwrap()).unwrap();
            assert_eq!(restored.selected_server().unwrap(), server);
            assert!(
                restored
                    .select_provider(&format!("{server}/v1"), vec![])
                    .is_err()
            );
            assert_eq!(restored.selected_server().unwrap(), server);
            restored
                .select_provider(&server, vec!["first".into()])
                .unwrap();
            restored.select_provider(&server, vec![]).unwrap();
            assert_eq!(restored.model, "first");
            a.go(crate::View::Chat);
            a.dispatch(SetupModel, cx);
            assert_eq!(a.panel.overlay, Some(crate::panels::Layer::Model));
            assert!(a.panel.download.is_none());
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn copying_a_saved_error_keeps_the_answer_private_until_the_record_is_selected(
    cx: &mut TestAppContext,
) {
    use crate::panels::{ErrorSource::*, Operation::*, op};
    cx.add_window(Desktop::new)
        .update(cx, |a, _, cx| {
            a.data = Store::default();
            a.data.new_chat(String::new(), String::new());
            let c = &mut a.data.chats[0];
            let id = c.id.clone();
            c.events = vec![
                json!({"scope":"legacy","historicalRun":{"error":"Interrupted","status":"failed",
          "exchanges":[{"kind":"Model","request":{"body":{"model":"local"}},
          "response":{"text":"Partial","failure":{"reason":"Generation stopped."}}}]}}),
            ];
            c.messages = vec![crate::store::Message {
                role: "assistant".into(),
                time: 100,
                incomplete: true,
                saved_error: "Interrupted".into(),
                event_range: Some([0, 1]),
                ..Default::default()
            }];
            a.go(crate::View::Chat);
            let copy = |source| op(CopyFailure(id.clone(), source, "Interrupted".into()));
            a.action(copy(Message(0, 100)), cx).unwrap();
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().unwrap(),
                "Koala error\nError: Interrupted"
            );
            assert!(a.action(copy(Message(0, 101)), cx).is_err());
            assert!(a.action(copy(Record(0)), cx).is_err());
            a.action(op(ShowSavedFailure(id.clone(), 0, 0)), cx)
                .unwrap();
            a.action(copy(Record(0)), cx).unwrap();
            assert!(
                cx.read_from_clipboard()
                    .unwrap()
                    .text()
                    .unwrap()
                    .contains("Generation stopped.")
            );
            let until = a.panel.copied_failure.as_ref().unwrap().2;
            assert!(a.expire_copy_notice(until));
            assert!(a.panel.copied_failure.is_none());
        })
        .unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn tab_reveals_a_file_in_both_scroll_areas_without_changing_chat_or_opening_it(
    cx: &mut TestAppContext,
) {
    use gpui::{px, size};
    for width in [390., 1180.] {
        let (app, cx) = cx.add_window_view(Desktop::new);
        cx.simulate_resize(size(px(width), px(748.)));
        app.update_in(cx, |a, _, cx| {
            a.data = Store::default();
            a.data.new_chat(String::new(), String::new());
            let owner = a.data.current.clone();
            let root = a.profile.as_ref().unwrap().code_folder(&owner).unwrap();
            for i in 0..25 {
                std::fs::write(root.join(format!("script-{i:02}.txt")), "Example").unwrap();
            }
            a.go(crate::View::Files);
            cx.notify();
        });
        cx.run_until_parked();
        let action = "#chat-file-actions/script-24.txt";
        app.update_in(cx, |a, _, cx| {
            let before = {
                let keys = a.fields.borrow();
                let i = keys.iter().position(|k| k == action).unwrap();
                keys[i - 1].clone()
            };
            a.focus_field(&before);
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("tab");
        cx.run_until_parked();
        app.update_in(cx, |a, _, cx| {
            assert_eq!(a.editor.key, action);
            let panel = &a.panel;
            assert!(
                panel.directory_scroll.offset().y < px(-300.),
                "directory at {width}: {:?}",
                panel.directory_scroll.offset()
            );
            if width < 600. {
                assert!(
                    panel.source_scroll.offset().y < px(-30.),
                    "source: {:?}",
                    panel.source_scroll.offset()
                );
            }
            assert!(panel.file_menu.is_none() && a.file.is_empty());
            assert_eq!(panel.terminal_scroll.offset().y, px(0.));
            assert_eq!(a.history.offset().y, px(0.));
            let at_end = panel.directory_scroll.offset().y;
            let outer = panel.source_scroll.offset();
            assert!(a.scroll_keys("pageup"));
            assert!(panel.directory_scroll.offset().y > at_end);
            assert_eq!(outer, panel.source_scroll.offset());
            a.focus_and_reveal("#chat-file-actions/script-00.txt");
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert!(app.read(cx).panel.directory_scroll.offset().y > px(-35.));
        });
    }
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn file_menu_tab_skips_closed_actions_and_resize_dismisses_them(cx: &mut TestAppContext) {
    use gpui::{px, size};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.simulate_resize(size(px(1180.), px(748.)));
    let action = "#chat-file-actions/a.rs";
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.data.new_chat(String::new(), String::new());
        let folder = a
            .profile
            .as_ref()
            .unwrap()
            .code_folder(&a.data.current)
            .unwrap();
        for file in ["a.rs", "b.rs"] {
            fs::write(folder.join(file), "fn main(){}").unwrap();
        }
        a.go(crate::View::Files);
        a.focus_and_reveal(action);
        cx.notify();
    });
    cx.run_until_parked();
    let (before, after) = cx.update(|_, cx| {
        let fields = app.read(cx).fields.borrow();
        let i = fields.iter().position(|s| s == action).unwrap();
        (fields[i - 1].clone(), fields[i + 1].clone())
    });
    for (key, expected) in [
        ("tab", after.as_str()),
        ("shift-tab", before.as_str()),
        ("escape", action),
        ("resize", action),
    ] {
        app.update_in(cx, |a, _, cx| {
            a.focus_and_reveal(action);
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|_, cx| assert!(app.read(cx).panel.file_menu.is_some()));
        if key == "resize" {
            cx.simulate_resize(size(px(390.), px(748.)));
        } else {
            cx.simulate_keystrokes(key);
        }
        cx.run_until_parked();
        cx.update(|_, cx| {
            let a = app.read(cx);
            assert!(a.panel.file_menu.is_none(), "{key}");
            assert_eq!(a.editor.key, expected, "{key}");
            assert!(a.file.is_empty() && a.terminal.is_none());
        });
    }
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn show_changes_scrolls_past_context_only_when_the_edit_is_clipped(cx: &mut TestAppContext) {
    use gpui::{px, size};
    for width in [390., 1180.] {
        let (app, cx) = cx.add_window_view(Desktop::new);
        cx.simulate_resize(size(px(width), px(748.)));
        app.update_in(cx, |a, _, cx| {
            a.data = Store::default();
            a.go(crate::View::Files);
            a.file = "sample.txt".into();
            a.panel.single = Some("/example/sample.txt".into());
            a.track_file();
            a.original = "one\ntwo\nthree\nfour\n".into();
            a.put("source", "one\ntwo\nthree\nnew\n");
            a.dispatch(Toggle("diff".into()), cx);
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|_, cx| {
            let a = app.read(cx);
            let scroll = &a.panel.source_scroll;
            let diff = scroll.bounds_for_item(scroll.children_count() - 3).unwrap();
            let edit_bottom = diff.bottom() + scroll.offset().y;
            if width < 600. {
                assert!(diff.top() + scroll.offset().y < scroll.bounds().top());
                assert!(
                    edit_bottom <= scroll.bounds().bottom() && edit_bottom > scroll.bounds().top(),
                    "{:?} {:?} {:?}",
                    diff,
                    scroll.bounds(),
                    scroll.offset()
                );
            } else {
                assert!(diff.top() + scroll.offset().y >= scroll.bounds().top());
            }
            assert_eq!(a.get("source"), "one\ntwo\nthree\nnew\n");
        });
    }
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn inspector_search_finds_compressed_events_and_discards_stale_results(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation::*, op};
    let clock = cx.executor();
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.data.new_chat(String::new(), String::new());
        let mut log = crate::stream_record::Recorder::default();
        for i in 0..70 {
            let marker = if i == 67 {
                "quoted \"🌙\""
            } else {
                "earlier"
            };
            log.record(
                &json!({"message":{"content":"x","note":marker},"done":i==69}),
                false,
            );
        }
        a.data.chats[0].events = vec![
            json!({"request":{"model":"local"}}),
            json!({"usage":{"complete":true},"modelStream":log.finish()}),
            json!({"response":"result"}),
        ];
        a.dispatch(op(Show(Layer::Flow, a.data.current.clone())), cx);
        a.put("ext_query", "earlier");
        cx.notify();
    });
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert!(a.panel.stream_search.as_ref().unwrap().pending);
        a.put("ext_query", "quoted \"🌙\"");
        cx.notify();
    });
    cx.run_until_parked();
    clock.advance_clock(std::time::Duration::from_millis(200));
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        let search = a.panel.stream_search.as_ref().unwrap();
        assert!(!search.pending && !search.failed);
        let turns = crate::exchanges::inspector(&a.data.chats[0].events);
        let (text, range) = search.excerpt(&turns[0]).unwrap();
        assert_eq!(&text[range], "quoted \"🌙\"");
        assert_eq!(search.page(1), Some(1));
        a.dispatch(op(Detail(1, "stream".into())), cx);
        assert_eq!(a.get("ext_match"), "1");
        a.dispatch(Close, cx);
        a.dispatch(Close, cx);
        a.data.new_chat(String::new(), String::new());
        a.dispatch(op(Show(Layer::Flow, a.data.current.clone())), cx);
        a.put("ext_query", "quoted \"🌙\"");
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|_, cx| assert!(app.read(cx).panel.stream_search.is_none()));
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn unsent_prompt_is_never_copied_to_a_different_default_project(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.tab = Tab::Code;
        for id in ["one", "two"] {
            a.data.projects.push(Project {
                id: id.into(),
                name: id.into(),
                code: true,
                ..Default::default()
            });
        }
        a.go(crate::View::Chat);
        a.dispatch(Toggle("option1".into()), cx);
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_input("Draft A");
    app.update_in(cx, |a, _, cx| {
        assert!(a.data.chats.is_empty());
        a.data.projects.swap(0, 1);
        assert!(a.start_first_message().is_err());
        assert!(a.data.chats.is_empty());
        assert!(a.commit_input("prompt", "Draft A!".into()).is_err());
        assert!(a.get("prompt").is_empty());
        assert!(!a.composer_options()[1]);
        a.commit_input("prompt", "Draft B".into()).unwrap();
        a.data.projects.swap(0, 1);
        a.go(crate::View::Chat);
        assert_eq!(a.get("prompt"), "Draft A");
        assert!(a.composer_options()[1]);
        a.dispatch(New("two".into()), cx);
        assert_eq!(a.data.project, "two");
        assert!(a.get("prompt").is_empty() && !a.composer_options()[1]);
        assert_eq!(a.data.chats.len(), 1);
        let saved = serde_json::to_string(&a.data).unwrap();
        assert!(!saved.contains("Draft A") && !saved.contains("Draft B"));
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn close_and_quit_wait_for_one_answer_and_recheck_saves(cx: &mut TestAppContext) {
    use crate::desktop_menu::CloseWindow;
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    assert!(cx.simulate_close());
    let stop = app.update_in(cx, |app, _, cx| {
        app.data = Store::default();
        app.go(crate::View::Chat);
        app.commit_input("prompt", "Private draft".into()).unwrap();
        let pending = pending_turn();
        let flag = pending.stop.clone();
        app.jobs.insert("test".into(), pending);
        cx.notify();
        flag
    });
    cx.run_until_parked();
    assert!(!cx.simulate_close());
    assert!(!cx.simulate_close());
    assert!(cx.has_pending_prompt());
    assert!(!cx.pending_prompt().unwrap().0.contains("Private draft"));
    cx.simulate_prompt_answer("Keep open");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert!(!stop.load(std::sync::atomic::Ordering::Acquire));
    app.update_in(cx, |app, _, _| {
        assert!(app.jobs.contains_key("test"));
        assert_eq!(app.get("prompt"), "Private draft");
    });

    cx.dispatch_action(crate::QuitApp);
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Keep open");
    cx.run_until_parked();
    cx.dispatch_action(CloseWindow);
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    app.update_in(cx, |app, _, _| {
        app.dirty = false;
        app.recovery.failure = "Disk full".into();
    });
    cx.simulate_prompt_answer("Close");
    cx.run_until_parked();
    app.update_in(cx, |app, _, _| {
        assert!(app.error.contains("recover"));
        assert!(!app.recovery.close_pending);
        app.recovery.failure.clear();
    });
    assert!(!stop.load(std::sync::atomic::Ordering::Acquire));
    cx.dispatch_action(CloseWindow);
    cx.run_until_parked();
    cx.simulate_prompt_answer("Close");
    cx.cx.run_until_parked();
    assert!(cx.cx.update(|app| app.windows().is_empty()));
    assert!(stop.load(std::sync::atomic::Ordering::Acquire));
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn close_protects_editors_pulls_and_unassigned_messages(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    for step in 0..4 {
        app.update_in(cx, |app, _, cx| {
            app.go(crate::View::Chat);
            match step {
                0 => app.open(Modal::Project, String::new()),
                1 => app.open(Modal::Agent, String::new()),
                2 => {
                    app.panel.download = Some(crate::model_download::Download {
                        progress: Default::default(),
                        stop: Cancel::default(),
                    })
                }
                _ => {
                    app.panel.download = None;
                    app.commit_input("prompt", "Window only".into()).unwrap();
                    app.dispatch(Nav(Tab::Code), cx);
                }
            }
            cx.notify();
        });
        cx.run_until_parked();
        assert!(!cx.simulate_close());
        cx.simulate_prompt_answer("Keep open");
        cx.run_until_parked();
        app.update_in(cx, |app, _, _| {
            assert!(!app.recovery.close_pending);
            if let Some(download) = &app.panel.download {
                assert!(!download.stop.load(std::sync::atomic::Ordering::Acquire));
            }
        });
    }
}

#[cfg(all(feature = "snapshots", unix))]
#[gpui::test]
fn background_terminal_gets_close_confirmation_only_while_running(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    let owner = app.update_in(cx, |a, _, cx| {
        a.data = Store::default();
        a.data.new_chat(String::new(), String::new());
        a.go(crate::View::Files);
        let mut terminal = crate::terminal::sample();
        terminal.finished = false;
        a.terminal = Some(terminal);
        let owner = a.data.current.clone();
        a.data.new_chat(String::new(), String::new());
        a.go(crate::View::Files);
        assert!(a.terminal.is_none());
        cx.notify();
        owner
    });
    cx.run_until_parked();
    assert!(!cx.simulate_close());
    cx.simulate_prompt_answer("Keep open");
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.current = owner;
        a.go(crate::View::Files);
        a.terminal.as_mut().unwrap().finished = true;
        a.go(crate::View::Chat);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.simulate_close());
    assert!(!cx.has_pending_prompt());
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn tool_tabs_keep_the_project_and_skip_the_inactive_tab(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    let owner = app.update_in(cx, |a, _, cx| {
        a.data.begin_chat("", false).unwrap();
        a.commit_input("prompt", "Saved text".into()).unwrap();
        a.go(crate::View::Tools);
        a.focus_field("#tool-tab/Tools");
        cx.notify();
        a.data.current.clone()
    });
    cx.run_until_parked();
    for (key, tab) in [
        ("left", "Groups"),
        ("right", "Tools"),
        ("end", "Groups"),
        ("home", "Tools"),
    ] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        app.update_in(cx, |a, _, _| {
            assert_eq!(a.panel.section, tab);
            assert_eq!(a.editor.key, format!("#tool-tab/{tab}"));
            assert_eq!(a.data.current, owner);
            assert_eq!(a.data.chat().unwrap().draft, "Saved text");
        });
    }
    cx.simulate_keystrokes("tab enter");
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.modal, Some(Modal::Tool));
        assert_eq!(a.editing, "search");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn recent_tool_removal_offers_keyboard_undo_without_regranting_access(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation::ArchiveItem, op, show};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.ext.catalog.push(crate::Definition {
            id: "sample".into(),
            name: "Sample".into(),
            ..Default::default()
        });
        a.data.projects.push(Project {
            id: "sample-project".into(),
            tools: vec!["sample".into()],
            ..Default::default()
        });
        a.go(crate::View::Tools);
        a.dispatch(show(Layer::Script, "sample"), cx);
        a.dispatch(op(ArchiveItem), cx);
        a.dispatch(op(ArchiveItem), cx);
        assert_eq!(a.editor.key, "#undo-tool/sample");
        assert!(a.data.ext.catalog[0].archived);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        assert!(!a.data.ext.catalog[0].archived);
        assert!(a.data.projects[0].tools.is_empty());
        assert!(a.panel.recent_tool_removal.is_none());
        assert_eq!(a.editor.key, "#edit-tool/sample");
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update_in(cx, |a, _, _| {
        assert_eq!(a.panel.overlay, Some(Layer::Script));
        assert_eq!(a.panel.key, "sample");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn resizing_and_returning_from_group_edits_keeps_focus_and_grants(cx: &mut TestAppContext) {
    use crate::panels::{Layer, Operation::*, op, show};
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.dispatch(Open(Modal::Project, String::new()), cx);
        a.put("name", "New project draft");
        a.put("tool/search", "true");
        a.put("show_groups", "true");
        a.dispatch(op(Widen), cx);
        a.dispatch(op(Expand), cx);
        assert!(a.panel.max);
        assert_eq!(a.editor.key, "#editor-maximize");
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert!(!a.panel.max && a.panel.wide_editor);
        a.dispatch(op(Expand), cx);
        a.dispatch(op(Widen), cx);
        assert!(!a.panel.max && a.panel.wide_editor);
        assert_eq!(a.editor.key, "#editor-width");
        a.dispatch(show(Layer::Group, ""), cx);
        a.put("ext_name", "Local helpers");
        a.dispatch(op(Commit), cx);
        assert!(!a.error.is_empty());
        assert_eq!(a.panel.overlay, Some(Layer::Group));
        a.put("member/code", "true");
        a.dispatch(op(Widen), cx);
        a.dispatch(op(Expand), cx);
        a.dispatch(op(Widen), cx);
        assert!(a.panel.wide_overlay && !a.panel.max_overlay);
        a.dispatch(op(Commit), cx);
        assert_eq!(a.editor.key, "#new-group", "{}", a.error);
        assert!(!a.yes("tool/code"));
        let id = a.data.ext.groups.last().unwrap().id.clone();
        a.dispatch(show(Layer::Group, &id), cx);
        a.put("ext_name", "Revised helpers");
        a.dispatch(op(Commit), cx);
        assert_eq!(a.editor.key, format!("#edit-group/{id}"));
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        assert_eq!(a.panel.overlay, Some(Layer::Group));
        assert_eq!(a.get("ext_name"), "Revised helpers");
        a.dispatch(op(ArchiveItem), cx);
        a.dispatch(op(ArchiveItem), cx);
        assert_eq!(a.editor.key, "#new-group");
        assert!(a.yes("tool/search") && !a.yes("tool/code"));
        assert_eq!(a.get("name"), "New project draft");
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn panel_full_screen_releases_only_the_window_it_expanded(cx: &mut TestAppContext) {
    use crate::{
        View,
        panels::{Layer, Operation::*, op, show},
    };
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, w, cx| {
        assert!(!w.is_fullscreen());
        a.dispatch(New(String::new()), cx);
        a.dispatch(Go(View::Workspace), cx);
        a.dispatch(op(Full), cx);
    });
    cx.run_until_parked();
    app.update_in(cx, |a, w, _| assert!(a.panel.full && w.is_fullscreen()));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    app.update_in(cx, |a, w, _| {
        assert!(!a.panel.full && !w.is_fullscreen());
        assert_eq!(a.view, View::Workspace);
        assert_eq!(a.editor.key, "#workspace-size");
        w.toggle_fullscreen();
    });
    cx.run_until_parked();
    for _ in 0..2 {
        app.update_in(cx, |a, _, cx| a.dispatch(op(Full), cx));
        cx.run_until_parked();
        app.update_in(cx, |_, w, _| assert!(w.is_fullscreen()));
    }
    app.update_in(cx, |_, w, _| w.toggle_fullscreen());
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        let id = a.data.current.clone();
        a.dispatch(show(Layer::Flow, &id), cx);
        a.dispatch(op(Expand), cx);
    });
    cx.run_until_parked();
    app.update_in(cx, |a, w, _| {
        assert!(a.panel.max_overlay && w.is_fullscreen())
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    app.update_in(cx, |a, w, cx| {
        assert_eq!(a.panel.overlay, Some(Layer::Flow));
        assert!(!w.is_fullscreen() && !a.panel.max_overlay);
        a.dispatch(op(Expand), cx);
    });
    cx.run_until_parked();
    app.update_in(cx, |a, w, cx| {
        assert!(w.is_fullscreen());
        a.dispatch(Close, cx);
    });
    cx.run_until_parked();
    app.update_in(cx, |a, w, _| {
        assert!(a.panel.overlay.is_none() && !w.is_fullscreen())
    });
}

#[test]
fn only_default_groups_follow_the_markdown_template_without_changing_grants() {
    let mut data = Store::default();
    data.initialize_groups();
    let mut stored = serde_json::to_value(&data).unwrap();
    stored["ext"]
        .as_object_mut()
        .unwrap()
        .remove("default_groups");
    let mut legacy: Store = serde_json::from_value(stored).unwrap();
    let add = |d: &mut Store, key: &str| {
        d.ext.catalog.push(crate::Definition {
            id: key.into(),
            enabled: true,
            template: crate::python_tools::MARKDOWN.into(),
            ..Default::default()
        });
        d.refresh_web_group();
    };
    add(&mut legacy, "local");
    assert_eq!(legacy.ext.groups[0].tools.len(), 3);
    add(&mut data, "local");
    add(&mut data, "other");
    assert_eq!(data.ext.groups[0].tools.last().unwrap(), "local");
    add(&mut data, "koala-website-to-markdown");
    assert_eq!(data.ext.groups[0].tools.len(), 4);
    assert_eq!(
        data.ext.groups[0].tools.last().unwrap(),
        "koala-website-to-markdown"
    );
    assert!(data.projects.is_empty() && data.agents.is_empty());
}

#[test]
fn denied_computer_use_reaches_the_model_and_inspector_without_another_action() {
    for retry in [true, false] {
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let responder = std::thread::spawn(move || {
            answer_fixture(&listener, |_| {
                json!({"tool":"computer","app":"org.example.notes","action":"inspect"}).to_string()
            });
            answer_fixture(&listener, |body| {
                assert!(
                    body["messages"]
                        .to_string()
                        .contains(crate::services::DENIED)
                );
                if retry {
                    json!({"tool":"calculate","expression":"2+3"}).to_string()
                } else {
                    json!({"answer":"Access declined."}).to_string()
                }
            });
        });
        let mut scope = Scope {
            tools: vec!["computer".into(), "calculate".into()],
            steps: 2,
            minutes: 1,
            ..Default::default()
        };
        scope.grants.computer_fixture = Some(|request, events| {
            assert_eq!(request["model"], "fixture");
            events.push(json!({"app":request["app"],"at":1,"status":"requested"}));
            events.push(json!({"app":request["app"],"at":2,"status":"denied"}));
            Err(crate::services::DENIED.into())
        });
        let task = engine::Task {
            server,
            body: json!({"model":"fixture","messages":[]}),
            owner: "sample".into(),
            connections: vec![],
            scope,
            paused: Default::default(),
        };
        let (tx, rx) = async_channel::unbounded();
        assert_eq!(
            task.run(&tx, Cancel::default()).unwrap_err(),
            crate::services::DENIED
        );
        responder.join().unwrap();
        let mut tools = vec![];
        let mut reply = None;
        while let Ok(event) = rx.try_recv() {
            match event {
                Event::Tool(t, _) => tools.push(t),
                Event::Final(s) => reply = Some(s),
                _ => {}
            }
        }
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["confirmations"][1]["status"], "denied");
        assert_eq!(tools[0]["error"], crate::services::DENIED);
        assert_eq!(reply.as_deref(), (!retry).then_some("Access declined."));
    }
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn stop_control_records_the_first_cause_and_does_not_restart(cx: &mut TestAppContext) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    cx.run_until_parked();
    app.update_in(cx, |a, _, cx| {
        a.data.new_chat(String::new(), "trial".into());
        let key = a.data.current.clone();
        a.jobs.insert(key.clone(), pending_turn());
        a.receive(&key, Event::Request(json!({"model":"selected"})));
        a.dispatch(Stop, cx);
        a.jobs[&key].cancel(crate::failure::StopCause::Shutdown);
        a.receive(&key, Event::Response("Partial".into(), String::new()));
        a.receive(&key, Event::End(Err("Stopped.".into())));
        let c = a.data.chat().unwrap();
        assert_eq!(
            c.events.last().unwrap()["failure"]["source"],
            "stop_control"
        );
        assert_eq!(crate::run_report::status(c, false), "Stopped");
        assert!(!c.checkpoint.running && !a.jobs.contains_key(&key));
    });
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn network_provider_save_preserves_the_active_model_until_discovery(cx: &mut TestAppContext) {
    cx.add_window(Desktop::new).update(cx, |app, _, cx| {
        app.go(crate::View::Model);
        let active = app.data.selected_server().unwrap();
        app.dispatch(Choose("provider".into(), "add-local-model".into()), cx);
        app.put("password", "dummy");
        app.put("local_endpoint", "http://192.168.42.7:11434");
        assert!(app.get("password").is_empty());
        app.dispatch(Save, cx);
        assert!(app.modal.is_none(), "{}", app.error);
        assert_eq!(app.data.selected_server().unwrap(), active);
        let saved = app.data.connections[0].local.as_ref().unwrap().reference();
        app.receive("", Event::Models(saved.clone(), vec!["demo".into()]));
        assert_eq!(app.data.selected_server().unwrap(), saved);
        assert_eq!(app.pull_server().unwrap(), saved);
        assert_eq!(app.data.model, "demo");
        assert!(!app.data.network_enabled);
        app.data.new_chat(String::new(), String::new());
        let request = app.data.request(app.data.chat().unwrap()).unwrap();
        assert_eq!(request["model"], "demo");
        assert!(request.get("enable_tools").is_none());
        assert!(request["options"].is_object());
    }).unwrap();
}

#[cfg(feature = "snapshots")]
#[gpui::test]
fn network_tab_waits_for_explicit_selection_and_ignores_stale_results(cx: &mut TestAppContext) {
    cx.add_window(Desktop::new)
        .update(cx, |app, _, cx| {
            app.data.model = "original".into();
            let original = app.data.server.clone();
            app.go(crate::View::Network);
            app.put("server", "https://example.org");
            app.dispatch(Connect, cx);
            assert!(!app.error.is_empty() && !app.server_check);
            let url = "http://192.168.42.7:11434";
            app.put("server", format!("{url}/"));
            let target = app.data.network_target(app.get("server")).unwrap();
            assert_eq!(target, url);
            app.receive("", Event::NetworkModels(target.clone(), Err("offline".into())));
            assert!(matches!(app.network_models, Some((_, Err(_)))));
            let names = vec!["first".to_string(), "second".to_string()];
            app.receive("", Event::NetworkModels(target.clone(), Ok(names.clone())));
            app.put("server", "http://192.168.42.8:11434");
            app.receive("", Event::NetworkModels(target.clone(), Ok(names.clone())));
            assert!(app.network_models.is_none());
            app.put("server", url);
            app.receive("", Event::NetworkModels(target, Ok(names)));
            app.dispatch(Choose("network_model".into(), "unknown".into()), cx);
            assert!(app.data.connections.is_empty());
            assert_eq!(app.data.server, original);
            assert_eq!(app.data.model, "original");
            app.dispatch(Choose("network_model".into(), "second".into()), cx);
            assert!(app.error.is_empty(), "{}", app.error);
            assert_eq!(app.data.server, url);
            assert_eq!(app.data.model, "second");
            assert_eq!(app.data.custom_server(), (original.as_str(), "original"));
            app.dispatch(Choose("network_model".into(), "first".into()), cx);
            assert_eq!(app.data.connections.len(), 1);
            assert_eq!(app.data.model, "first");
            assert!(app.share.is_none() && !app.data.network_enabled);
            app.go(crate::View::Model);
            assert_eq!(app.get("server"), url);
            assert_eq!(app.get("saved_server"), app.data.connections[0].id);
            app.go(crate::View::Network);
            assert_eq!(app.get("server"), url);
            assert!(app.network_models.is_none());
        })
        .unwrap();
}
