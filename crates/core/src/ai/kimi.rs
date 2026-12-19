//! Kimi Code CLI. TESTED against real logs and the upstream 2.10.1 source.
//!
//! `$KIMI_CODE_HOME/sessions/<workspace>/<session>/agents/<agent>/wire.jsonl`
//! (default `~/.kimi-code`). Each durable `usage.record` is one request's
//! usage, not a cumulative total. The session index supplies the working
//! directory without reading conversation metadata.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{Adapter, Emitter, Env, Request, ScanCx, ToolInfo, list_files, project_name, uint};

pub const INFO: ToolInfo = ToolInfo {
    id: "kimi",
    title: "Kimi Code CLI",
    tokens: true,
    tested: true,
    note: "Counts usage from main and subagent session logs, including cache reads and writes.",
};

pub struct Kimi;

impl Adapter for Kimi {
    fn info(&self) -> &'static ToolInfo {
        &INFO
    }

    fn default_roots(&self, env: &Env) -> Vec<PathBuf> {
        vec![
            env.path("KIMI_CODE_HOME")
                .unwrap_or_else(|| env.home.join(".kimi-code")),
        ]
    }

    fn files(&self, root: &Path) -> Vec<PathBuf> {
        let sessions = root.join("sessions");
        let base = if sessions.is_dir() {
            sessions
        } else {
            root.to_path_buf()
        };
        list_files(&base, &["jsonl"], 5)
            .into_iter()
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n == "wire.jsonl")
            })
            .collect()
    }

    fn scan(&self, root: &Path, cx: &mut ScanCx<'_>) {
        let mut projects = BTreeMap::new();
        cx.plain_lines(&root.join("session_index.jsonl"), |line| {
            let Ok(v) = serde_json::from_str::<Value>(line) else {
                return;
            };
            if let (Some(id), Some(work)) = (v["sessionId"].as_str(), v["workDir"].as_str()) {
                projects.insert(id.to_string(), project_name(work));
            }
        });
        for f in self.files(root) {
            if cx.cancelled() {
                return;
            }
            let session = path_part(&f, 3);
            let agent = path_part(&f, 1);
            let project = projects.get(&session).cloned().unwrap_or_default();
            cx.jsonl(&f, true, |line, em| {
                parse_line(line, &session, &agent, &project, em);
            });
        }
    }
}

fn path_part(path: &Path, ancestor: usize) -> String {
    path.ancestors()
        .nth(ancestor)
        .and_then(|p| p.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn parse_line(line: &str, session: &str, agent: &str, project: &str, em: &mut Emitter<'_>) {
    if !line.contains("\"usage.record\"") {
        return;
    }
    let Ok(v) = serde_json::from_str::<Value>(line) else {
        em.parse_error();
        return;
    };
    if v["type"].as_str() != Some("usage.record") || !v["usage"].is_object() {
        return;
    }
    let Some(time_ms) = v["time"].as_i64() else {
        return;
    };
    let u = &v["usage"];
    let agent = v["agentId"].as_str().unwrap_or(agent);
    let model = v["model"].as_str().unwrap_or("");
    let scope = v["usageScope"].as_str().unwrap_or("");
    let (input, output, cache_read, cache_write) = (
        uint(&u["inputOther"]),
        uint(&u["output"]),
        uint(&u["inputCacheRead"]),
        uint(&u["inputCacheCreation"]),
    );
    let id_key =
        format!("{agent}:{time_ms}:{model}:{scope}:{input}:{output}:{cache_read}:{cache_write}");
    em.request(Request {
        tool: INFO.id,
        id_key: &id_key,
        time_ms,
        session,
        model,
        project,
        input,
        output,
        cache_read,
        cache_write,
    });
}
