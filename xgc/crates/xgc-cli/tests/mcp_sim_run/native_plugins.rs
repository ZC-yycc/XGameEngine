//! 用非 PE 文件标记原生装载边界。真正的行为与日志由独立 DLL 验收覆盖。

use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{json, Value as Json};
use xgc_base::{scene_catalog::SceneCatalog, sha256, EntityId};
use xgc_store::{
    save_project, save_world, NativePluginDeclaration, ProjectContent, ProjectManifest,
    PROJECT_FORMAT_VERSION,
};
use xgc_world::{ComponentData, ComponentId, EntityData, Transform, WorldData};

use super::{request, tool, tool_result, Scratch};

const MANIFEST: &str = "project.xgc";
const SCENE: &str = "Scenes/main.json";
const INPUT: &str = "input.ron";
const VALID_INPUT: &str = r#"InputMap(actions: {"Jump": [Key(Space)]})"#;
const TRUST: &str = "--trust-native-plugin";
const LOAD_ERROR: &str = "装载原生插件失败";
const FIRST_DLL: &str = "Plugins/behaviors.dll";
const FIRST_METADATA: &str = "Plugins/behaviors.json";
const BEHAVIORS: &[u8] = include_bytes!("../../../../examples/behaviors-plugin/plugin.json");
const LATER_DLL: &str = "Plugins/later.dll";
const LATER_METADATA: &str = "Plugins/later.json";
const LATER_DESCRIPTION: &[u8] = br#"{
    "format_version": 1, "plugin_id": "preview-later",
    "components": [{"id": 2147483651, "name": "preview.later", "summary": "", "fields": [],
        "behavior": {"callback_id": 1, "state_len": 0, "hooks": {"update": {"reads": [], "writes": []}}}
    }]
}"#;

#[test]
fn native_preview_requires_the_exact_startup_grant_set() {
    let scratch = Scratch::new();
    let root = &scratch.0;
    let [first, later] = project(root);
    let (dll, description) = first.split_once(':').unwrap();
    let wrong_dll = format!("{}:{description}", "0".repeat(64));
    let wrong_description = format!("{dll}:{}", "0".repeat(64));
    let cases: [(&[&str], &[&str]); 5] = [
        (&[&first], &["缺少授权", LATER_DLL]),
        (&[&wrong_dll, &later], &["缺少授权", "多余授权"]),
        (&[&wrong_description, &later], &["缺少授权", "多余授权"]),
        (&[&first, &later, &first], &["授权重复"]),
        (&[&first, &later, &wrong_description], &["多余授权"]),
    ];
    for protocol in [Protocol::Mcp, Protocol::Serve] {
        with_session(protocol, None, &[], |session| {
            if protocol.is_mcp() {
                session.check_tools();
            }
            session.load(root);
            // 即使请求知道正确的两个摘要，也不能靠 RPC 字段赋权。
            for key in ["grant", "grants", "trust_native_plugin"] {
                let mut args = preview(root);
                args[key] = json!([first, later]);
                session.reject("sim.run", args, &[key]);
            }
            session.reject("sim.run", preview(root), &["native_plugins", "缺少授权"]);
        });
        for (grants, diagnostics) in cases {
            with_session(protocol, Some(root), grants, |session| {
                session.load(root);
                let error = session.reject("sim.run", preview(root), diagnostics);
                assert!(error.contains("native_plugins"), "{error}");
            });
        }
    }
}

#[test]
fn native_preview_needs_the_pinned_canonical_manifest_and_a_registered_edit_scene() {
    let scratch = Scratch::new();
    let root = scratch.0.join("pinned");
    let foreign = scratch.0.join("other copy");
    let [first, later] = project(&root);
    assert_eq!(project(&foreign), [first.clone(), later.clone()]);
    for file in [
        MANIFEST,
        SCENE,
        INPUT,
        FIRST_DLL,
        FIRST_METADATA,
        LATER_DLL,
        LATER_METADATA,
    ] {
        assert_eq!(
            fs::read(root.join(file)).unwrap(),
            fs::read(foreign.join(file)).unwrap()
        );
    }
    let manifest = root.join(MANIFEST);
    let alternate = root.join("alternate.xgc");
    fs::copy(&manifest, &alternate).unwrap();
    for (protocol, pinned, requested) in [
        (
            Protocol::McpStdio,
            root.clone(),
            root.join("Scenes/../project.xgc"),
        ),
        (Protocol::Serve, manifest.clone(), root.clone()),
    ] {
        // 授权按整个集合匹配，颠倒命令行顺序不影响按清单验证的首库。
        with_session(protocol, Some(&pinned), &[&later, &first], |session| {
            let trace = session.invoke("sim.run", json!({"frames": 1, "record": true}));
            let trace_id = trace["trace_id"].as_str().unwrap();
            session.load(&root);
            let before = session.invoke("world.snapshot", json!({}));
            session.reject("sim.run", json!({"frames": 1}), &["native_plugins"]);
            // 同项目根但清单不同，或选了别的项目根，都会失去当前登记场景。
            session.reject_project(preview(&alternate));
            session.reject_project(preview(&foreign));

            // 启动固定项目、请求项目、作者场景三个身份都要匹配。作者与请求一致
            // 也不能把启动者对另一份相同字节的项目授权挪过来。
            session.load(&foreign);
            session.reject_project(preview(&foreign));
            session.reject_project(preview(&requested));
            session.load(&root);
            // 这只证明装载门槛已通过，不是插件运行成功。
            session.reject(
                "sim.run",
                preview(&requested),
                &[LOAD_ERROR, "behaviors.dll"],
            );
            assert_eq!(session.invoke("world.snapshot", json!({})), before);

            session.invoke("world.restore", json!({"data": before["data"]}));
            assert_eq!(session.invoke("world.snapshot", json!({})), before);
            session.reject_project(preview(&requested));
            assert_eq!(
                session.invoke("sim.replay", json!({"trace_id": trace_id})),
                json!({"trace_id": trace_id, "matched": true, "frames_run": 1, "first_divergence": null})
            );
        });
    }
}

#[test]
fn native_preview_checks_input_and_all_plugin_files_before_first_load() {
    let scratch = Scratch::new();
    let root = &scratch.0;
    let [first, later] = project(root);
    with_session(Protocol::Mcp, Some(root), &[&first, &later], |session| {
        session.load(root);
        let input = root.join(INPUT);
        fs::write(&input, "InputMap(actions: [").unwrap();
        session.reject("sim.run", preview(root), &["输入映射", INPUT]);
        fs::write(input, VALID_INPUT).unwrap();

        let manifest = root.join(MANIFEST);
        let original = fs::read_to_string(&manifest).unwrap();
        let (_, later_description) = later.split_once(':').unwrap();
        fs::write(&manifest, original.replace(later_description, "invalid")).unwrap();
        session.reject(
            "sim.run",
            preview(root),
            &["native_plugins", LATER_METADATA],
        );
        fs::write(manifest, original).unwrap();

        for file in [LATER_METADATA, LATER_DLL] {
            let path = root.join(file);
            let original = fs::read(&path).unwrap();
            let mut changed = original.clone();
            // 在编辑场景装入之后修改，并保持 JSON 合法，防止依赖旧的核验结果。
            changed.push(b'\n');
            fs::write(&path, changed).unwrap();
            session.reject(
                "sim.run",
                preview(root),
                &["native_plugins", "SHA-256", file],
            );
            fs::write(path, original).unwrap();
        }
        session.reject("sim.run", preview(root), &[LOAD_ERROR, "behaviors.dll"]);
    });
}

#[test]
fn malformed_native_preview_flags_exit_two_without_protocol_output() {
    let scratch = Scratch::new();
    let root = &scratch.0;
    let [first, _] = project(root);
    let project = root.to_str().unwrap();
    let cases: [(&[&str], &str); 4] = [
        (&[TRUST, &first], "--project"),
        (&["--project"], "--project"),
        (&["--project", project, TRUST], "SHA-256"),
        (&["--project", project, TRUST, "a:b"], "授权"),
    ];
    for protocol in [Protocol::Mcp, Protocol::Serve] {
        for (args, diagnostic) in cases {
            let output = protocol.command().args(args).output().unwrap();
            let stderr = String::from_utf8(output.stderr).unwrap();
            assert_eq!(
                output.status.code(),
                Some(2),
                "{protocol:?} {args:?}: {stderr}"
            );
            assert!(output.stdout.is_empty(), "{:?}", output.stdout);
            assert!(
                stderr.contains(diagnostic),
                "{protocol:?} {args:?}: {stderr}"
            );
            assert!(!stderr.contains(LOAD_ERROR), "{stderr}");
        }
    }
}

fn project(root: &Path) -> [String; 2] {
    fs::create_dir_all(root.join("Plugins")).unwrap();
    fs::create_dir_all(root.join("Scenes")).unwrap();
    // 使用真实描述的原文摘要，但两份 .dll 都是文本探针，测试不构建 DLL。
    let declarations = [
        (
            FIRST_DLL,
            FIRST_METADATA,
            &b"first non-PE probe"[..],
            BEHAVIORS,
        ),
        (
            LATER_DLL,
            LATER_METADATA,
            &b"later non-PE probe"[..],
            LATER_DESCRIPTION,
        ),
    ]
    .map(|(library, metadata, dll, description)| {
        fs::write(root.join(library), dll).unwrap();
        fs::write(root.join(metadata), description).unwrap();
        NativePluginDeclaration {
            metadata: metadata.into(),
            library: library.into(),
            metadata_sha256: digest(description),
            library_sha256: digest(dll),
        }
    });
    let grants = declarations
        .each_ref()
        .map(|entry| format!("{}:{}", entry.library_sha256, entry.metadata_sha256));
    fs::write(root.join(INPUT), VALID_INPUT).unwrap();
    save_project(
        &root.join(MANIFEST),
        &ProjectManifest {
            format_version: PROJECT_FORMAT_VERSION,
            game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
            next_entity_id: 100,
            name: "Native preview probe".into(),
            scene_catalog: SceneCatalog::from_world_paths(SCENE, [SCENE]),
            content: ProjectContent {
                models: "Models".into(),
                textures: "Textures".into(),
                audio: "Audio".into(),
                shaders: None,
                prefabs: "Prefabs".into(),
                scripts: "Scripts".into(),
            },
            search_paths: Vec::new(),
            input: Some(INPUT.into()),
            render: Default::default(),
            quality: Default::default(),
            layers: Default::default(),
            native_plugins: declarations.into(),
        },
    )
    .unwrap();
    let mut actor = EntityData::new(EntityId::from_raw(1));
    actor.components = vec![
        ComponentData::from_component(&Transform::default()),
        ComponentData {
            component: ComponentId(0x8000_0001),
            fields: Vec::new(),
        },
    ];
    save_world(
        &root.join(SCENE),
        &WorldData {
            next_id: 2,
            entities: vec![actor],
            ..WorldData::default()
        },
    )
    .unwrap();
    grants
}

fn digest(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in sha256(bytes).unwrap() {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

fn preview(project: &Path) -> Json {
    json!({"frames": 1, "project": project, "record": true})
}

#[derive(Clone, Copy, Debug)]
enum Protocol {
    Mcp,
    McpStdio,
    Serve,
}

impl Protocol {
    fn command(self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_xgc"));
        match self {
            Self::Mcp => command.arg("mcp"),
            Self::McpStdio => command.args(["mcp", "stdio"]),
            Self::Serve => command.arg("serve"),
        };
        command
    }

    fn is_mcp(self) -> bool {
        matches!(self, Self::Mcp | Self::McpStdio)
    }
}

struct Session {
    protocol: Protocol,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Session {
    fn send(&mut self, req: Json) -> Json {
        writeln!(self.stdin, "{req}").unwrap();
        self.stdin.flush().unwrap();
        let mut line = String::new();
        assert_ne!(self.stdout.read_line(&mut line).unwrap(), 0, "{req}");
        let res: Json = serde_json::from_str(&line).unwrap_or_else(|err| panic!("{err}: {line}"));
        assert_eq!(res["jsonrpc"], "2.0", "{res}");
        assert_eq!(res["id"], req["id"], "{res}");
        res
    }

    fn call(&mut self, method: &str, args: Json) -> Json {
        let id = self.next_id;
        self.next_id += 1;
        if self.protocol.is_mcp() {
            self.send(tool(id, &method.replace('.', "_"), args))
        } else {
            self.send(request(id, method, args))
        }
    }

    fn invoke(&mut self, method: &str, args: Json) -> Json {
        let res = self.call(method, args);
        assert!(res.get("error").is_none(), "{method}: {res}");
        if self.protocol.is_mcp() {
            tool_result(&res)
        } else {
            res.get("result").unwrap().clone()
        }
    }

    fn load(&mut self, root: &Path) {
        let loaded = self.invoke("world.load", json!({"path": root.join(SCENE)}));
        assert_eq!(loaded["next_entity_id"], "100", "{loaded}");
        assert_eq!(loaded["entities"], 1, "{loaded}");
    }

    #[track_caller]
    fn reject(&mut self, method: &str, args: Json, expected: &[&str]) -> String {
        let res = self.call(method, args);
        let error = if self.protocol.is_mcp() {
            assert!(res.get("error").is_none(), "{res}");
            assert_eq!(res["result"]["isError"], true, "{res}");
            assert_eq!(res["result"]["content"][0]["type"], "text", "{res}");
            &res["result"]["content"][0]["text"]
        } else {
            assert!(res.get("result").is_none(), "{res}");
            assert_eq!(res["error"]["code"], -32000, "{res}");
            &res["error"]["message"]
        };
        let error = error.as_str().unwrap();
        for &diagnostic in expected {
            assert!(error.contains(diagnostic), "缺少诊断 {diagnostic}：{res}");
        }
        assert_eq!(
            error.contains(LOAD_ERROR),
            expected.contains(&LOAD_ERROR),
            "{res}"
        );
        error.into()
    }

    #[track_caller]
    fn reject_project(&mut self, args: Json) {
        let error = self.reject("sim.run", args, &["native_plugins"]);
        assert!(
            error.contains("项目") || error.contains("登记场景"),
            "{error}"
        );
    }

    fn check_tools(&mut self) {
        let listing = self.send(request(self.next_id, "tools/list", json!({})));
        self.next_id += 1;
        let tools = listing["result"]["tools"].as_array().unwrap();
        for (name, required, fields) in [
            (
                "sim_run",
                "frames",
                &["frames", "dt", "project", "watch", "record"][..],
            ),
            ("sim_replay", "trace_id", &["trace_id"][..]),
        ] {
            let sim = tools.iter().find(|tool| tool["name"] == name).unwrap();
            let schema = &sim["inputSchema"];
            assert_eq!(schema["required"], json!([required]));
            assert_eq!(schema["additionalProperties"], false);
            let properties = schema["properties"].as_object().unwrap();
            assert_eq!(properties.len(), fields.len());
            assert!(fields.iter().all(|field| properties.contains_key(*field)));
        }
    }
}

fn with_session(
    protocol: Protocol,
    project: Option<&Path>,
    grants: &[&str],
    run: impl FnOnce(&mut Session),
) {
    let mut command = protocol.command();
    if let Some(project) = project {
        command.arg("--project").arg(project);
    }
    for &grant in grants {
        command.args([TRUST, grant]);
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut session = Session {
        protocol,
        stdin: child.stdin.take().unwrap(),
        stdout: BufReader::new(child.stdout.take().unwrap()),
        next_id: 1,
    };
    let mut stderr = child.stderr.take().unwrap();
    // 让意外日志也能被收集，避免管道填满后阻塞等待 JSON 行的测试。
    let stderr = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.read_to_end(&mut bytes).unwrap();
        bytes
    });
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if protocol.is_mcp() {
            let init = session.send(request(
                0,
                "initialize",
                json!({"protocolVersion": "2025-06-18"}),
            ));
            assert_eq!(init["result"]["protocolVersion"], "2025-06-18", "{init}");
        }
        run(&mut session);
    }));
    let Session {
        stdin, mut stdout, ..
    } = session;
    drop(stdin);
    if outcome.is_err() {
        // Windows 上即使断言失败也回收子进程，以免锁住测试二进制。
        let _ = child.kill();
    }
    let mut trailing = Vec::new();
    stdout.read_to_end(&mut trailing).unwrap();
    let status = child.wait().unwrap();
    let stderr = stderr.join().unwrap();
    if let Err(panic) = outcome {
        if !stderr.is_empty() {
            eprintln!("{command:?}: {}", String::from_utf8_lossy(&stderr));
        }
        std::panic::resume_unwind(panic);
    }
    assert_eq!(
        status.code(),
        Some(0),
        "{command:?}: {}",
        String::from_utf8_lossy(&stderr)
    );
    assert!(stderr.is_empty(), "{}", String::from_utf8_lossy(&stderr));
    assert!(
        trailing.is_empty(),
        "{}",
        String::from_utf8_lossy(&trailing)
    );
}
