use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use gtk4 as gtk;
use gtk4::prelude::*;
use serde_json::{Value, json};

use crate::documents;
use crate::{CURRENT_VIEWER, Document, Viewer};

const APP_NAME: &str = "columba";
const JSON_RPC_VERSION: &str = "2.0";
const AGENT_PROTOCOL_VERSION: i64 = 1;
const ACTIVE_FILE_NAME: &str = "sirius-columba.active";
const SOCKET_PREFIX: &str = "sirius-columba-";
const SOCKET_SUFFIX: &str = ".sock";
const SOCKET_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_RETRY_TIMEOUT: Duration = Duration::from_secs(2);
const CONNECT_RETRY_INTERVAL: Duration = Duration::from_millis(100);
const SEARCH_CONTEXT_CHARS: usize = 40;
const DEFAULT_SEARCH_LIMIT: usize = 50;
const MAX_SEARCH_LIMIT: usize = 500;

fn runtime_directory() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
}

fn active_file_path_in(runtime: &Path) -> PathBuf {
    runtime.join(ACTIVE_FILE_NAME)
}

fn instance_socket_name(pid: u32) -> String {
    format!("{SOCKET_PREFIX}{pid}{SOCKET_SUFFIX}")
}

fn instance_socket_path_in(runtime: &Path, pid: u32) -> PathBuf {
    runtime.join(instance_socket_name(pid))
}

pub fn socket_path() -> PathBuf {
    if let Some(path) = std::env::var_os("SIRIUS_AGENT_SOCKET") {
        return PathBuf::from(path);
    }
    instance_socket_path_in(&runtime_directory(), std::process::id())
}

fn active_file_path() -> PathBuf {
    active_file_path_in(&runtime_directory())
}

fn parse_pid(text: &str) -> Option<u32> {
    let text = text.trim();
    if text.is_empty() || !text.chars().all(|character| character.is_ascii_digit()) {
        return None;
    }
    text.parse::<u32>().ok().filter(|pid| *pid > 0)
}

fn read_active_pid_in(runtime: &Path) -> Option<u32> {
    fs::read_to_string(active_file_path_in(runtime))
        .ok()
        .as_deref()
        .and_then(parse_pid)
}

fn write_active_pid_in(runtime: &Path, pid: u32) -> Result<(), String> {
    let path = active_file_path_in(runtime);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            format!(
                "could not create agent runtime directory {}: {error}",
                parent.display()
            )
        })?;
    }
    let temporary = runtime.join(format!("{ACTIVE_FILE_NAME}.{pid}.tmp"));
    fs::write(&temporary, format!("{pid}\n"))
        .map_err(|error| format!("could not write {}: {error}", temporary.display()))?;
    if let Err(error) = fs::set_permissions(&temporary, fs::Permissions::from_mode(0o600)) {
        let _ = fs::remove_file(&temporary);
        return Err(format!("could not secure {}: {error}", temporary.display()));
    }
    if let Err(error) = fs::rename(&temporary, &path) {
        let _ = fs::remove_file(&temporary);
        return Err(format!("could not replace {}: {error}", path.display()));
    }
    Ok(())
}

fn clear_active_if_pid_in(runtime: &Path, pid: u32) -> bool {
    let path = active_file_path_in(runtime);
    let Ok(contents) = fs::read_to_string(&path) else {
        return false;
    };
    if parse_pid(&contents) != Some(pid) {
        return false;
    }
    fs::remove_file(path).is_ok()
}

fn instance_sockets_in(runtime: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(runtime) else {
        return Vec::new();
    };
    let mut paths = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str()?;
            let pid = name
                .strip_prefix(SOCKET_PREFIX)?
                .strip_suffix(SOCKET_SUFFIX)?;
            if pid.is_empty() || !pid.chars().all(|character| character.is_ascii_digit()) {
                return None;
            }
            let path = entry.path();
            path.exists().then_some(path)
        })
        .collect::<Vec<_>>();
    paths.sort();
    paths
}

fn resolve_socket_path_in(runtime: &Path, override_path: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(path) = override_path {
        return Ok(path.to_path_buf());
    }
    if let Some(pid) = read_active_pid_in(runtime) {
        let path = instance_socket_path_in(runtime, pid);
        if path.exists() {
            return Ok(path);
        }
    }
    let sockets = instance_sockets_in(runtime);
    match sockets.len() {
        0 => Err(format!(
            "Columba is not running. Open a Columba window before using its agent tools (looked in {}).",
            runtime.display()
        )),
        1 => Ok(sockets[0].clone()),
        count => Err(format!(
            "Multiple Columba windows are running ({count} instance sockets in {}); set SIRIUS_AGENT_SOCKET to choose one or make the target window active.",
            runtime.display()
        )),
    }
}

fn resolve_socket_path() -> Result<PathBuf, String> {
    let override_path = std::env::var_os("SIRIUS_AGENT_SOCKET").map(PathBuf::from);
    resolve_socket_path_in(&runtime_directory(), override_path.as_deref())
}

pub fn start() -> Result<(), String> {
    let path = socket_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            format!(
                "could not create agent socket directory {}: {error}",
                parent.display()
            )
        })?;
    }
    if path.exists() {
        if UnixStream::connect(&path).is_ok() {
            return Err(format!("agent socket already in use at {}", path.display()));
        }
        let _ = fs::remove_file(&path);
    }
    let listener = UnixListener::bind(&path)
        .map_err(|error| format!("could not bind agent socket {}: {error}", path.display()))?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
        .map_err(|error| format!("could not secure agent socket {}: {error}", path.display()))?;
    thread::Builder::new()
        .name("columba-agent".into())
        .spawn(move || {
            for stream in listener.incoming() {
                match stream {
                    Ok(stream) => {
                        let _ = thread::Builder::new()
                            .name("columba-agent-client".into())
                            .spawn(move || {
                                let _ = serve_connection(stream);
                            });
                    }
                    Err(error) => eprintln!("columba agent accept failed: {error}"),
                }
            }
        })
        .map_err(|error| format!("could not start agent listener: {error}"))?;
    mark_active();
    Ok(())
}

pub fn mark_active() {
    if let Err(error) = write_active_pid_in(&runtime_directory(), std::process::id()) {
        eprintln!("columba: could not record active agent instance: {error}");
    }
}

pub fn shutdown() {
    let _ = fs::remove_file(socket_path());
    if !clear_active_if_pid_in(&runtime_directory(), std::process::id()) {
        let active = active_file_path();
        if active.exists() {
            eprintln!(
                "columba: left {} in place because it names another window",
                active.display()
            );
        }
    }
}

fn serve_connection(stream: UnixStream) -> std::io::Result<()> {
    let reader = BufReader::new(stream.try_clone()?);
    let mut writer = stream;
    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let Some(response) = dispatch_on_main_thread(line) else {
            continue;
        };
        writer.write_all(response.as_bytes())?;
        writer.write_all(b"\n")?;
        writer.flush()?;
    }
    Ok(())
}

fn dispatch_on_main_thread(line: String) -> Option<String> {
    let (sender, receiver) = mpsc::sync_channel(1);
    gtk::glib::MainContext::default().invoke(move || {
        let _ = sender.send(handle_line(&line));
    });
    match receiver.recv_timeout(SOCKET_TIMEOUT) {
        Ok(response) => response,
        Err(_) => Some(rpc_error(
            Value::Null,
            -32603,
            "Columba did not answer the agent request".into(),
        )),
    }
}

fn handle_line(line: &str) -> Option<String> {
    let request: Value = match serde_json::from_str(line) {
        Ok(request) => request,
        Err(error) => {
            return Some(rpc_error(
                Value::Null,
                -32700,
                format!("parse error: {error}"),
            ));
        }
    };
    let id = request.get("id").cloned()?;
    let method = request.get("method").and_then(Value::as_str);
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        Some("system.hello") => Ok(json!({
            "app": APP_NAME,
            "version": env!("CARGO_PKG_VERSION"),
            "protocol": AGENT_PROTOCOL_VERSION,
            "capabilities": ["documents"],
        })),
        Some("agent.describe") => Ok(json!({
            "server": {
                "name": APP_NAME,
                "version": env!("CARGO_PKG_VERSION"),
            },
            "tools": tool_definitions(),
        })),
        Some("agent.call") => Ok(call_tool(&params)),
        Some(other) => Err((-32601, format!("unknown method `{other}`"))),
        None => Err((-32600, "missing method".into())),
    };
    Some(match result {
        Ok(result) => rpc_result(id, result),
        Err((code, message)) => rpc_error(id, code, message),
    })
}

fn rpc_result(id: Value, result: Value) -> String {
    json!({
        "jsonrpc": JSON_RPC_VERSION,
        "id": id,
        "result": result,
    })
    .to_string()
}

fn rpc_error(id: Value, code: i64, message: String) -> String {
    json!({
        "jsonrpc": JSON_RPC_VERSION,
        "id": id,
        "error": { "code": code, "message": message },
    })
    .to_string()
}

fn call_tool(params: &Value) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return tool_error("agent.call requires a tool name".into());
    };
    let arguments = params
        .get("arguments")
        .filter(|arguments| !arguments.is_null())
        .cloned()
        .unwrap_or_else(|| json!({}));
    if !arguments.is_object() {
        return tool_error("tool arguments must be a JSON object".into());
    }
    let viewer = match CURRENT_VIEWER.with(|slot| slot.borrow().clone()) {
        Some(viewer) => viewer,
        None => return tool_error("Columba is not ready. Open a Columba window first.".into()),
    };
    match call_viewer_tool(&viewer, name, &arguments) {
        Ok(result) => tool_result(result),
        Err(message) => tool_error(message),
    }
}

fn call_viewer_tool(viewer: &Rc<Viewer>, name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "list_documents" => tool_list_documents(viewer),
        "read_document" => tool_read_document(viewer, args),
        "read_page" => tool_read_page(viewer, args),
        "search_document" => tool_search_document(viewer, args),
        "open_document" => tool_open_document(viewer, args),
        "goto_page" => tool_goto_page(viewer, args),
        "get_outline" => tool_get_outline(viewer, args),
        "activate_document" => tool_activate_document(viewer, args),
        "get_selection" => tool_get_selection(viewer, args),
        other => Err(format!("unknown tool `{other}`")),
    }
}

fn tool_result(value: Value) -> Value {
    let text = serde_json::to_string_pretty(&value).unwrap_or_else(|_| "{}".to_string());
    json!({
        "content": [{ "type": "text", "text": text }],
    })
}

fn tool_error(message: String) -> Value {
    json!({
        "content": [{ "type": "text", "text": message }],
        "isError": true,
    })
}

fn active_index(viewer: &Rc<Viewer>) -> Option<usize> {
    let documents = viewer.documents.borrow();
    if documents.is_empty() {
        return None;
    }
    Some(viewer.active_tab.get().min(documents.len() - 1))
}

fn same_path(first: &Path, second: &Path) -> bool {
    if first == second {
        return true;
    }
    match (fs::canonicalize(first), fs::canonicalize(second)) {
        (Ok(first), Ok(second)) => first == second,
        _ => false,
    }
}

fn find_open_document(viewer: &Rc<Viewer>, target: &Path) -> Option<usize> {
    viewer.documents.borrow().iter().position(|document| {
        same_path(&document.source_path, target) || same_path(&document.path, target)
    })
}

fn resolve_document(viewer: &Rc<Viewer>, args: &Value) -> Result<usize, String> {
    if let Some(id) = args.get("id") {
        let id = id
            .as_u64()
            .ok_or_else(|| "`id` must be a non-negative integer".to_string())?;
        return viewer
            .documents
            .borrow()
            .iter()
            .position(|document| document.id == id)
            .ok_or_else(|| format!("no open document with id {id}"));
    }
    if let Some(path) = args.get("path") {
        let path = path
            .as_str()
            .ok_or_else(|| "`path` must be a string".to_string())?;
        return find_open_document(viewer, Path::new(path))
            .ok_or_else(|| format!("document `{path}` is not open"));
    }
    active_index(viewer).ok_or_else(|| "no active document".to_string())
}

fn document_snapshot(viewer: &Rc<Viewer>, index: usize, document: &Document) -> Value {
    let source = document.source_path.display().to_string();
    let name = document
        .source_path
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_else(|| document.title.clone());
    let mut snapshot = json!({
        "id": document.id,
        "path": source,
        "source_path": source,
        "title": document.title,
        "name": name,
        "active": active_index(viewer) == Some(index),
        "current_page": document.current_page.get() + 1,
        "page_count": document.page_count,
    });
    if document.path != document.source_path {
        snapshot["working_pdf_path"] = json!(document.path.display().to_string());
    }
    snapshot
}

fn snapshot_at(viewer: &Rc<Viewer>, index: usize) -> Result<Value, String> {
    let documents = viewer.documents.borrow();
    let document = documents
        .get(index)
        .ok_or_else(|| "no such open document".to_string())?;
    Ok(document_snapshot(viewer, index, document))
}

fn tool_list_documents(viewer: &Rc<Viewer>) -> Result<Value, String> {
    let documents = viewer
        .documents
        .borrow()
        .iter()
        .enumerate()
        .map(|(index, document)| document_snapshot(viewer, index, document))
        .collect::<Vec<_>>();
    Ok(json!({ "documents": documents }))
}

fn tool_read_document(viewer: &Rc<Viewer>, args: &Value) -> Result<Value, String> {
    let index = resolve_document(viewer, args)?;
    let (snapshot, page_count, start, end, pages, text) = {
        let documents = viewer.documents.borrow();
        let document = documents
            .get(index)
            .ok_or_else(|| "no such open document".to_string())?;
        let (start, end) = parse_page_range(args, document.page_count)?;
        let pages = (start..=end)
            .map(|page| {
                json!({
                    "page": page,
                    "text": document.page_texts.get(page - 1).cloned().unwrap_or_default(),
                })
            })
            .collect::<Vec<_>>();
        let text = pages
            .iter()
            .filter_map(|page| page.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n\n");
        (
            document_snapshot(viewer, index, document),
            document.page_count,
            start,
            end,
            pages,
            text,
        )
    };
    Ok(json!({
        "document": snapshot,
        "page_range": {
            "start_page": start,
            "end_page": end,
            "page_count": page_count,
            "inclusive": true,
        },
        "text": text,
        "pages": pages,
    }))
}

fn tool_read_page(viewer: &Rc<Viewer>, args: &Value) -> Result<Value, String> {
    let page = required_page(args, "page")?;
    let index = resolve_document(viewer, args)?;
    let (snapshot, page_count, text, page_size) = {
        let documents = viewer.documents.borrow();
        let document = documents
            .get(index)
            .ok_or_else(|| "no such open document".to_string())?;
        check_page_within(page, document.page_count, "page")?;
        (
            document_snapshot(viewer, index, document),
            document.page_count,
            document
                .page_texts
                .get(page - 1)
                .cloned()
                .unwrap_or_default(),
            document.page_sizes.get(page - 1).copied(),
        )
    };
    let page_size = page_size.map(|(width, height)| {
        json!({
            "width": width,
            "height": height,
        })
    });
    Ok(json!({
        "document": snapshot,
        "page": page,
        "page_count": page_count,
        "text": text,
        "page_size": page_size,
    }))
}

fn tool_search_document(viewer: &Rc<Viewer>, args: &Value) -> Result<Value, String> {
    let query = args
        .get("query")
        .and_then(Value::as_str)
        .ok_or_else(|| "`query` is required".to_string())?;
    if query.trim().is_empty() {
        return Err("`query` must not be empty".into());
    }
    let limit = parse_search_limit(args)?;
    let index = resolve_document(viewer, args)?;
    let (snapshot, page_count, start, end, hits, total_matches) = {
        let documents = viewer.documents.borrow();
        let document = documents
            .get(index)
            .ok_or_else(|| "no such open document".to_string())?;
        let (start, end) = parse_page_filter(args, document.page_count)?;
        let (hits, total_matches) = search_pages(
            &document.page_texts,
            query,
            start,
            end,
            limit,
            SEARCH_CONTEXT_CHARS,
        );
        (
            document_snapshot(viewer, index, document),
            document.page_count,
            start,
            end,
            hits,
            total_matches,
        )
    };
    let matches = hits
        .iter()
        .map(|hit| {
            json!({
                "page": hit.page,
                "start": hit.text_match.start,
                "end": hit.text_match.end,
                "text": hit.text_match.text,
                "context": hit.text_match.context,
                "context_start": hit.text_match.context_start,
                "context_end": hit.text_match.context_end,
            })
        })
        .collect::<Vec<_>>();
    let returned = matches.len();
    Ok(json!({
        "document": snapshot,
        "query": query,
        "page_range": {
            "start_page": start,
            "end_page": end,
            "page_count": page_count,
            "inclusive": true,
        },
        "limit": limit,
        "returned": returned,
        "total_matches": total_matches,
        "truncated": returned < total_matches,
        "match_offset_unit": "character",
        "matches": matches,
    }))
}

fn tool_open_document(viewer: &Rc<Viewer>, args: &Value) -> Result<Value, String> {
    let path = args
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| "`path` is required".to_string())?;
    if path.trim().is_empty() {
        return Err("`path` must not be empty".into());
    }
    let path = std::path::absolute(Path::new(path)).unwrap_or_else(|_| PathBuf::from(path));
    if !path.is_file() {
        return Err(format!("`{}` is not a readable file", path.display()));
    }
    if !documents::is_supported(&path) {
        return Err(format!(
            "`{}` is not a supported document type (supported: {})",
            path.display(),
            documents::SUPPORTED_EXTENSIONS.join(", ")
        ));
    }
    let desired_page = optional_page(args, "page")?;
    if let Some(index) = find_open_document(viewer, &path) {
        if let Some(page) = desired_page {
            let documents = viewer.documents.borrow();
            let page_count = documents
                .get(index)
                .map(|document| document.page_count)
                .unwrap_or(0);
            check_page_within(page, page_count, "page")?;
        }
        activate_document_index(viewer, index);
        if let Some(page) = desired_page {
            viewer.goto_page(page - 1);
            viewer.update_visible_pages();
        }
        return Ok(json!({ "document": snapshot_at(viewer, index)? }));
    }
    viewer.open_document_result(path.clone())?;
    let Some(index) = find_open_document(viewer, &path) else {
        return Err(format!(
            "`{}` was opened but is not available to the agent; the cached converted PDF may already belong to another open document",
            path.display()
        ));
    };
    if let Some(page) = desired_page {
        let page_count = viewer
            .documents
            .borrow()
            .get(index)
            .map(|document| document.page_count)
            .unwrap_or(0);
        if let Err(error) = check_page_within(page, page_count, "page") {
            return Err(format!("opened `{}` but {error}", path.display()));
        }
        viewer.goto_page(page - 1);
        viewer.update_visible_pages();
    }
    viewer.window.present();
    Ok(json!({ "document": snapshot_at(viewer, index)? }))
}

fn tool_goto_page(viewer: &Rc<Viewer>, args: &Value) -> Result<Value, String> {
    let page = required_page(args, "page")?;
    let index = resolve_document(viewer, args)?;
    let page_count = viewer
        .documents
        .borrow()
        .get(index)
        .map(|document| document.page_count)
        .ok_or_else(|| "no such open document".to_string())?;
    check_page_within(page, page_count, "page")?;
    activate_document_index(viewer, index);
    viewer.goto_page(page - 1);
    viewer.update_visible_pages();
    Ok(json!({ "document": snapshot_at(viewer, index)? }))
}

fn tool_get_outline(viewer: &Rc<Viewer>, args: &Value) -> Result<Value, String> {
    let index = resolve_document(viewer, args)?;
    let (snapshot, outline) = {
        let documents = viewer.documents.borrow();
        let document = documents
            .get(index)
            .ok_or_else(|| "no such open document".to_string())?;
        let outline = document
            .outline
            .iter()
            .map(|entry| {
                json!({
                    "title": entry.title,
                    "page": entry.page + 1,
                    "depth": entry.depth,
                })
            })
            .collect::<Vec<_>>();
        (document_snapshot(viewer, index, document), outline)
    };
    Ok(json!({
        "document": snapshot,
        "outline": outline,
    }))
}

fn tool_activate_document(viewer: &Rc<Viewer>, args: &Value) -> Result<Value, String> {
    let index = resolve_document(viewer, args)?;
    activate_document_index(viewer, index);
    Ok(json!({ "document": snapshot_at(viewer, index)? }))
}

fn tool_get_selection(viewer: &Rc<Viewer>, args: &Value) -> Result<Value, String> {
    let index = resolve_document(viewer, args)?;
    let (snapshot, page, page_count, text) = {
        let documents = viewer.documents.borrow();
        let document = documents
            .get(index)
            .ok_or_else(|| "no such open document".to_string())?;
        let page_index = document.current_page.get();
        let text = document
            .pages
            .get(page_index)
            .and_then(|page| page.selection.selected_text());
        (
            document_snapshot(viewer, index, document),
            page_index + 1,
            document.page_count,
            text,
        )
    };
    let Some(text) = text else {
        return Err(format!(
            "no text is selected on page {page} of `{}`",
            snapshot
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or("the document")
        ));
    };
    Ok(json!({
        "document": snapshot,
        "page": page,
        "page_count": page_count,
        "text": text,
    }))
}

fn activate_document_index(viewer: &Rc<Viewer>, index: usize) {
    if viewer.active_tab.get() != index {
        viewer.activate_tab(index);
    }
    viewer.window.present();
}

fn optional_page(args: &Value, name: &str) -> Result<Option<usize>, String> {
    match args.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => {
            let page = value
                .as_u64()
                .ok_or_else(|| format!("`{name}` must be a positive integer"))?;
            if page == 0 {
                return Err(format!("`{name}` must be at least 1 (pages are 1-based)"));
            }
            usize::try_from(page)
                .map(Some)
                .map_err(|_| format!("`{name}` is too large"))
        }
    }
}

fn required_page(args: &Value, name: &str) -> Result<usize, String> {
    optional_page(args, name)?.ok_or_else(|| format!("`{name}` is required"))
}

fn check_page_within(page: usize, page_count: usize, name: &str) -> Result<(), String> {
    if page == 0 {
        return Err(format!("`{name}` must be at least 1 (pages are 1-based)"));
    }
    if page > page_count {
        return Err(format!(
            "`{name}` {page} is outside the document's 1-{page_count} pages"
        ));
    }
    Ok(())
}

fn parse_page_range(args: &Value, page_count: usize) -> Result<(usize, usize), String> {
    if page_count == 0 {
        return Err("the document has no pages".into());
    }
    let start = optional_page(args, "start_page")?.unwrap_or(1);
    let end = optional_page(args, "end_page")?.unwrap_or(page_count);
    check_page_within(start, page_count, "start_page")?;
    check_page_within(end, page_count, "end_page")?;
    if start > end {
        return Err(format!(
            "`start_page` {start} must be less than or equal to `end_page` {end}"
        ));
    }
    Ok((start, end))
}

fn parse_page_filter(args: &Value, page_count: usize) -> Result<(usize, usize), String> {
    let page = optional_page(args, "page")?;
    let has_range = ["start_page", "end_page"]
        .iter()
        .any(|name| args.get(*name).is_some_and(|value| !value.is_null()));
    if let Some(page) = page {
        if has_range {
            return Err("use either `page` or `start_page`/`end_page`, not both".into());
        }
        check_page_within(page, page_count, "page")?;
        return Ok((page, page));
    }
    parse_page_range(args, page_count)
}

fn parse_search_limit(args: &Value) -> Result<usize, String> {
    let limit = match args.get("limit") {
        None | Some(Value::Null) => DEFAULT_SEARCH_LIMIT as u64,
        Some(value) => value
            .as_u64()
            .ok_or_else(|| "`limit` must be a positive integer".to_string())?,
    };
    if limit == 0 || limit > MAX_SEARCH_LIMIT as u64 {
        return Err(format!("`limit` must be between 1 and {MAX_SEARCH_LIMIT}"));
    }
    Ok(limit as usize)
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TextMatch {
    start: usize,
    end: usize,
    text: String,
    context: String,
    context_start: usize,
    context_end: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SearchHit {
    page: usize,
    text_match: TextMatch,
}

fn find_text_matches(text: &str, query: &str, context_chars: usize) -> Vec<TextMatch> {
    let original = text.chars().collect::<Vec<_>>();
    let query = query
        .chars()
        .flat_map(char::to_lowercase)
        .collect::<Vec<_>>();
    if query.is_empty() {
        return Vec::new();
    }
    let mut folded = Vec::new();
    let mut origins = Vec::new();
    for (index, character) in original.iter().enumerate() {
        for lower in character.to_lowercase() {
            folded.push(lower);
            origins.push(index);
        }
    }
    let mut matches = Vec::new();
    let mut position = 0;
    while position + query.len() <= folded.len() {
        if folded[position..position + query.len()] == query[..] {
            let start = origins[position];
            let end = origins[position + query.len() - 1] + 1;
            let context_start = start.saturating_sub(context_chars);
            let context_end = (end + context_chars).min(original.len());
            matches.push(TextMatch {
                start,
                end,
                text: original[start..end].iter().collect(),
                context: original[context_start..context_end].iter().collect(),
                context_start,
                context_end,
            });
            position += query.len();
        } else {
            position += 1;
        }
    }
    matches
}

fn search_pages(
    page_texts: &[String],
    query: &str,
    start_page: usize,
    end_page: usize,
    limit: usize,
    context_chars: usize,
) -> (Vec<SearchHit>, usize) {
    let mut hits = Vec::new();
    let mut total = 0;
    for page in start_page..=end_page {
        let Some(text) = page_texts.get(page.saturating_sub(1)) else {
            continue;
        };
        for text_match in find_text_matches(text, query, context_chars) {
            total += 1;
            if hits.len() < limit {
                hits.push(SearchHit { page, text_match });
            }
        }
    }
    (hits, total)
}

fn tool_definitions() -> Value {
    json!([
        {
            "name": "list_documents",
            "description": "List the documents open in Columba with stable session ids, source paths, working converted-PDF paths, titles, active state, current page, and page count. Pages are 1-based.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        },
        {
            "name": "read_document",
            "description": "Read extracted text from an open Columba document. Choose the document by `id` or `path` (defaults to the active document). `start_page` and `end_page` are 1-based inclusive page numbers; omit both for the whole document. `path` may be the original source path or the working converted PDF path.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "path": { "type": "string" },
                    "start_page": { "type": "integer", "minimum": 1 },
                    "end_page": { "type": "integer", "minimum": 1 }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "read_page",
            "description": "Read the extracted text and metadata for one 1-based page of an open Columba document. Choose the document by `id` or `path`; defaults to the active document.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "path": { "type": "string" },
                    "page": { "type": "integer", "minimum": 1 }
                },
                "required": ["page"],
                "additionalProperties": false
            }
        },
        {
            "name": "search_document",
            "description": "Search extracted page text in an open Columba document, case-insensitively. Match `start` and `end` are 0-based character offsets within that page's text. Use `page` for one 1-based page or `start_page`/`end_page` for an inclusive range (not both); the default is all pages. `limit` defaults to 50 and is capped at 500; `total_matches` still counts every match.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "path": { "type": "string" },
                    "query": { "type": "string" },
                    "page": { "type": "integer", "minimum": 1 },
                    "start_page": { "type": "integer", "minimum": 1 },
                    "end_page": { "type": "integer", "minimum": 1 },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 500 }
                },
                "required": ["query"],
                "additionalProperties": false
            }
        },
        {
            "name": "open_document",
            "description": "Open a supported PDF, EPUB, DOCX, ODT, PPTX, or RTF file in Columba, or focus it if already open. Converted formats use Columba's normal cached-PDF conversion. Optionally navigate to a 1-based page. A Columba window must already be running; this tool does not launch it.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "path": { "type": "string" },
                    "page": { "type": "integer", "minimum": 1 }
                },
                "required": ["path"],
                "additionalProperties": false
            }
        },
        {
            "name": "goto_page",
            "description": "Navigate an open Columba document to a 1-based page, activating and focusing its tab first if needed. Choose the document by `id` or `path`; defaults to the active document.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "path": { "type": "string" },
                    "page": { "type": "integer", "minimum": 1 }
                },
                "required": ["page"],
                "additionalProperties": false
            }
        },
        {
            "name": "get_outline",
            "description": "Return the outline of an open Columba document as titles, 1-based destination pages, and depth (0 for top level). Choose the document by `id` or `path`; defaults to the active document.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "path": { "type": "string" }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "activate_document",
            "description": "Focus an open Columba document and bring its window forward. Choose the document by `id` or `path`; defaults to the active document.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "path": { "type": "string" }
                },
                "additionalProperties": false
            }
        },
        {
            "name": "get_selection",
            "description": "Return the text selected in the viewer UI and its 1-based page for an open Columba document. Selection exists only after a user selects text; otherwise the tool returns an error. Choose the document by `id` or `path`; defaults to the active document.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "integer" },
                    "path": { "type": "string" }
                },
                "additionalProperties": false
            }
        }
    ])
}

pub fn run_mcp() -> gtk::glib::ExitCode {
    let stdin = std::io::stdin();
    let mut input = BufReader::new(stdin.lock());
    let stdout = std::io::stdout();
    let mut output = stdout.lock();
    let mut line = String::new();
    loop {
        line.clear();
        match input.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(error) => {
                eprintln!("columba mcp: could not read stdin: {error}");
                return gtk::glib::ExitCode::FAILURE;
            }
        }
        if line.trim().is_empty() {
            continue;
        }
        let Some(response) = handle_mcp_line(&line) else {
            continue;
        };
        if writeln!(output, "{response}").is_err() || output.flush().is_err() {
            break;
        }
    }
    gtk::glib::ExitCode::SUCCESS
}

fn handle_mcp_line(line: &str) -> Option<String> {
    let request: Value = match serde_json::from_str(line) {
        Ok(request) => request,
        Err(error) => {
            return Some(rpc_error(
                Value::Null,
                -32700,
                format!("parse error: {error}"),
            ));
        }
    };
    let id = request.get("id").cloned()?;
    let method = request.get("method").and_then(Value::as_str);
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let result = match method {
        Some("initialize") => {
            let protocol_version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2025-06-18")
                .to_string();
            Ok(json!({
                "protocolVersion": protocol_version,
                "capabilities": {
                    "tools": { "listChanged": false }
                },
                "serverInfo": {
                    "name": APP_NAME,
                    "version": env!("CARGO_PKG_VERSION")
                },
                "instructions": "Controls the live Columba document viewer. Open Columba first; tools list, read, search, and navigate the open documents. No annotation or file mutation tools are exposed."
            }))
        }
        Some("ping") => Ok(json!({})),
        Some("server/discover") => Err((-32601, "Method not found".into())),
        Some("tools/list") => Ok(json!({ "tools": tool_definitions() })),
        Some("tools/call") => Ok(mcp_call_tool(&params)),
        Some(other) => Err((-32601, format!("unknown method `{other}`"))),
        None => Err((-32600, "missing method".into())),
    };
    Some(match result {
        Ok(result) => rpc_result(id, result),
        Err((code, message)) => rpc_error(id, code, message),
    })
}

fn mcp_call_tool(params: &Value) -> Value {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return tool_error("tools/call requires a tool name".into());
    };
    let arguments = params
        .get("arguments")
        .filter(|arguments| !arguments.is_null())
        .cloned()
        .unwrap_or_else(|| json!({}));
    match app_call(
        "agent.call",
        json!({ "name": name, "arguments": arguments }),
    ) {
        Ok(result) => result,
        Err(error) => tool_error(error),
    }
}

enum SocketCallError {
    Connect(String),
    Fatal(String),
}

fn call_socket(path: &Path, method: &str, params: &Value) -> Result<Value, SocketCallError> {
    let stream = UnixStream::connect(path).map_err(|error| {
        SocketCallError::Connect(format!(
            "could not connect to the Columba agent socket {}: {error}",
            path.display()
        ))
    })?;
    stream
        .set_read_timeout(Some(SOCKET_TIMEOUT))
        .map_err(|error| {
            SocketCallError::Fatal(format!("could not configure agent socket: {error}"))
        })?;
    stream
        .set_write_timeout(Some(SOCKET_TIMEOUT))
        .map_err(|error| {
            SocketCallError::Fatal(format!("could not configure agent socket: {error}"))
        })?;
    let mut reader = BufReader::new(stream.try_clone().map_err(|error| {
        SocketCallError::Fatal(format!("could not clone agent socket: {error}"))
    })?);
    let mut writer = stream;
    let request = json!({
        "jsonrpc": JSON_RPC_VERSION,
        "id": 1,
        "method": method,
        "params": params,
    });
    writeln!(writer, "{request}")
        .map_err(|error| SocketCallError::Fatal(format!("could not write to Columba: {error}")))?;
    writer.flush().map_err(|error| {
        SocketCallError::Fatal(format!("could not flush Columba request: {error}"))
    })?;
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).map_err(|error| {
            SocketCallError::Fatal(format!("could not read from Columba: {error}"))
        })?;
        if read == 0 {
            return Err(SocketCallError::Fatal(format!(
                "Columba closed the agent connection at {}",
                path.display()
            )));
        }
        let response: Value = serde_json::from_str(line.trim()).map_err(|error| {
            SocketCallError::Fatal(format!("invalid response from Columba: {error}"))
        })?;
        if let Some(error) = response.get("error") {
            return Err(SocketCallError::Fatal(
                error
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("Columba rejected the request")
                    .to_string(),
            ));
        }
        if response.get("id").and_then(Value::as_i64) == Some(1) {
            return response
                .get("result")
                .cloned()
                .ok_or_else(|| SocketCallError::Fatal("Columba response had no result".into()));
        }
    }
}

fn app_call(method: &str, params: Value) -> Result<Value, String> {
    let deadline = Instant::now() + CONNECT_RETRY_TIMEOUT;
    loop {
        let attempt = match resolve_socket_path() {
            Ok(path) => call_socket(&path, method, &params),
            Err(error) => Err(SocketCallError::Connect(error)),
        };
        match attempt {
            Ok(result) => return Ok(result),
            Err(SocketCallError::Fatal(error)) => return Err(error),
            Err(SocketCallError::Connect(error)) => {
                if Instant::now() >= deadline {
                    return Err(format!(
                        "{error} (waited {}s for a Columba window)",
                        CONNECT_RETRY_TIMEOUT.as_secs()
                    ));
                }
                thread::sleep(CONNECT_RETRY_INTERVAL);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempRuntime(PathBuf);

    impl TempRuntime {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "columba-agent-test-{}-{}",
                std::process::id(),
                TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempRuntime {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn page_range_defaults_to_the_whole_document() {
        assert_eq!(parse_page_range(&json!({}), 6).unwrap(), (1, 6));
        assert_eq!(
            parse_page_range(&json!({"start_page": 3}), 6).unwrap(),
            (3, 6)
        );
        assert_eq!(
            parse_page_range(&json!({"end_page": 4}), 6).unwrap(),
            (1, 4)
        );
        assert_eq!(
            parse_page_range(&json!({"start_page": 2, "end_page": 5}), 6).unwrap(),
            (2, 5)
        );
    }

    #[test]
    fn page_range_rejects_bad_bounds() {
        assert!(parse_page_range(&json!({"start_page": 0}), 6).is_err());
        assert!(parse_page_range(&json!({"start_page": 7}), 6).is_err());
        assert!(parse_page_range(&json!({"end_page": 7}), 6).is_err());
        assert!(parse_page_range(&json!({"start_page": 5, "end_page": 2}), 6).is_err());
        assert!(parse_page_range(&json!({"start_page": -1}), 6).is_err());
    }

    #[test]
    fn page_filter_accepts_one_page_or_a_range() {
        assert_eq!(parse_page_filter(&json!({"page": 4}), 6).unwrap(), (4, 4));
        assert_eq!(
            parse_page_filter(&json!({"start_page": 2, "end_page": 3}), 6).unwrap(),
            (2, 3)
        );
        assert!(parse_page_filter(&json!({"page": 4, "start_page": 2}), 6).is_err());
        assert!(parse_page_filter(&json!({"page": 9}), 6).is_err());
    }

    #[test]
    fn search_reports_page_structure_and_limit() {
        let pages = vec![
            "Alpha beta alpha".to_string(),
            "nothing here".to_string(),
            "ALPHA again".to_string(),
        ];
        let (hits, total) = search_pages(&pages, "alpha", 1, 3, 2, 10);
        assert_eq!(total, 3);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].page, 1);
        assert_eq!(hits[1].page, 1);
        let (hits, total) = search_pages(&pages, "alpha", 3, 3, 10, 10);
        assert_eq!(total, 1);
        assert_eq!(hits[0].page, 3);
        let (hits, total) = search_pages(&pages, "missing", 1, 3, 10, 10);
        assert!(hits.is_empty());
        assert_eq!(total, 0);
    }

    #[test]
    fn search_is_case_insensitive_with_character_offsets_and_context() {
        let matches = find_text_matches("Alpha beta ALPHA", "alpha", 4);
        assert_eq!(matches.len(), 2);
        assert_eq!((matches[0].start, matches[0].end), (0, 5));
        assert_eq!(matches[0].text, "Alpha");
        assert_eq!(matches[0].context, "Alpha bet");
        assert_eq!((matches[1].start, matches[1].end), (11, 16));
        assert_eq!(matches[1].text, "ALPHA");
        assert_eq!(matches[1].context, "eta ALPHA");
    }

    #[test]
    fn search_handles_unicode_case_folding_positions() {
        let matches = find_text_matches("İstanbul and İSTANBUL", "i̇", 8);
        assert_eq!(matches.len(), 2);
        assert_eq!((matches[0].start, matches[0].end), (0, 1));
        assert_eq!((matches[1].start, matches[1].end), (13, 14));
        assert_eq!(matches[0].text, "İ");
    }

    #[test]
    fn search_limit_validation() {
        assert_eq!(
            parse_search_limit(&json!({})).unwrap(),
            DEFAULT_SEARCH_LIMIT
        );
        assert_eq!(parse_search_limit(&json!({"limit": 1})).unwrap(), 1);
        assert_eq!(
            parse_search_limit(&json!({"limit": MAX_SEARCH_LIMIT})).unwrap(),
            MAX_SEARCH_LIMIT
        );
        assert!(parse_search_limit(&json!({"limit": 0})).is_err());
        assert!(parse_search_limit(&json!({"limit": MAX_SEARCH_LIMIT + 1})).is_err());
        assert!(parse_search_limit(&json!({"limit": "many"})).is_err());
    }

    #[test]
    fn instance_socket_and_active_paths_are_named_per_pid() {
        let runtime = Path::new("/run/user/1000");
        assert_eq!(instance_socket_name(4321), "sirius-columba-4321.sock");
        assert_eq!(
            instance_socket_path_in(runtime, 4321),
            runtime.join("sirius-columba-4321.sock")
        );
        assert_eq!(
            active_file_path_in(runtime),
            runtime.join("sirius-columba.active")
        );
        assert_eq!(parse_pid("4321\n"), Some(4321));
        assert_eq!(parse_pid("0"), None);
        assert_eq!(parse_pid("not-a-pid"), None);
    }

    #[test]
    fn active_file_is_preferred_then_a_single_instance_socket() {
        let runtime = TempRuntime::new();
        let first = runtime.path().join("sirius-columba-111.sock");
        let second = runtime.path().join("sirius-columba-222.sock");
        fs::write(&first, "").unwrap();
        fs::write(&second, "").unwrap();
        let error = resolve_socket_path_in(runtime.path(), None).unwrap_err();
        assert!(error.contains("Multiple Columba windows"), "{error}");
        write_active_pid_in(runtime.path(), 222).unwrap();
        assert_eq!(
            resolve_socket_path_in(runtime.path(), None).unwrap(),
            second
        );
        fs::remove_file(&second).unwrap();
        assert_eq!(resolve_socket_path_in(runtime.path(), None).unwrap(), first);
        fs::remove_file(&first).unwrap();
        assert!(
            resolve_socket_path_in(runtime.path(), None)
                .unwrap_err()
                .contains("Columba is not running")
        );
    }

    #[test]
    fn socket_override_wins_and_stale_active_pid_is_ignored() {
        let runtime = TempRuntime::new();
        let override_path = runtime.path().join("custom.sock");
        assert_eq!(
            resolve_socket_path_in(runtime.path(), Some(&override_path)).unwrap(),
            override_path
        );
        write_active_pid_in(runtime.path(), 999).unwrap();
        assert!(resolve_socket_path_in(runtime.path(), None).is_err());
        fs::write(runtime.path().join("sirius-columba-123.sock"), "").unwrap();
        assert_eq!(
            resolve_socket_path_in(runtime.path(), None).unwrap(),
            runtime.path().join("sirius-columba-123.sock")
        );
        fs::write(runtime.path().join("sirius-columba-x.sock"), "").unwrap();
        fs::write(runtime.path().join("other.sock"), "").unwrap();
        assert_eq!(
            instance_sockets_in(runtime.path()),
            vec![runtime.path().join("sirius-columba-123.sock")]
        );
    }

    #[test]
    fn active_file_is_cleared_only_for_the_matching_pid() {
        let runtime = TempRuntime::new();
        write_active_pid_in(runtime.path(), 111).unwrap();
        assert!(read_active_pid_in(runtime.path()) == Some(111));
        assert!(!clear_active_if_pid_in(runtime.path(), 222));
        assert!(read_active_pid_in(runtime.path()) == Some(111));
        assert!(clear_active_if_pid_in(runtime.path(), 111));
        assert!(read_active_pid_in(runtime.path()).is_none());
        assert!(fs::metadata(active_file_path_in(runtime.path())).is_err());
    }

    #[test]
    fn mcp_initialize_echoes_the_requested_protocol_version() {
        let request = json!({
            "jsonrpc": "2.0",
            "id": 0,
            "method": "initialize",
            "params": {
                "protocolVersion": "2025-11-25",
                "capabilities": {},
                "clientInfo": {"name": "test", "version": "1"}
            }
        })
        .to_string();
        let response: Value = serde_json::from_str(&handle_mcp_line(&request).unwrap()).unwrap();
        assert_eq!(response["result"]["protocolVersion"], "2025-11-25");
        assert_eq!(
            response["result"]["capabilities"]["tools"]["listChanged"],
            false
        );
        assert_eq!(response["result"]["serverInfo"]["name"], "columba");
    }

    #[test]
    fn mcp_discover_probe_is_promptly_rejected() {
        let request = json!({
            "jsonrpc": "2.0",
            "id": "server-discover-probe-1",
            "method": "server/discover",
            "params": {}
        })
        .to_string();
        let response: Value = serde_json::from_str(&handle_mcp_line(&request).unwrap()).unwrap();
        assert_eq!(response["error"]["code"], -32601);
        assert_eq!(response["id"], "server-discover-probe-1");
        assert!(response.get("result").is_none());
    }

    #[test]
    fn mcp_tools_list_works_without_a_columba_window() {
        let request = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/list",
            "params": {}
        })
        .to_string();
        let response: Value = serde_json::from_str(&handle_mcp_line(&request).unwrap()).unwrap();
        let tools = response["result"]["tools"].as_array().unwrap();
        let names = tools
            .iter()
            .filter_map(|tool| tool.get("name").and_then(Value::as_str))
            .collect::<Vec<_>>();
        for expected in [
            "list_documents",
            "read_document",
            "read_page",
            "search_document",
            "open_document",
            "goto_page",
            "get_outline",
            "activate_document",
            "get_selection",
        ] {
            assert!(names.contains(&expected), "missing tool {expected}");
        }
        assert!(tools.iter().all(|tool| tool.get("outputSchema").is_none()));
    }

    #[test]
    fn direct_protocol_describes_the_same_tools() {
        let request = json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "agent.describe",
            "params": {}
        })
        .to_string();
        let response: Value = serde_json::from_str(&handle_line(&request).unwrap()).unwrap();
        let tools = response["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().any(|tool| tool["name"] == "read_document"));
        assert_eq!(response["result"]["server"]["name"], "columba");
    }
}
