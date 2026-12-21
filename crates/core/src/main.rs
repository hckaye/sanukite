use anyhow::{Context, Result, bail, ensure};
use sanukite::{Vault, execute};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{self, BufRead, Write},
    path::PathBuf,
};

fn alias(name: &str) -> Result<PathBuf> {
    ensure!(
        !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_alphanumeric() || "_-".contains(c)),
        "invalid Vault name"
    );
    Ok(sanukite::state_home()?
        .join("registered")
        .join(format!("{name}.json")))
}
fn vault(spec: &str) -> Result<Value> {
    let input = PathBuf::from(spec);
    let folder = if input.is_absolute() {
        input
    } else {
        serde_json::from_slice::<PathBuf>(
            &fs::read(alias(spec)?).context("register a name or provide an absolute Vault path")?,
        )?
    };
    ensure!(folder.is_absolute() && folder.is_dir(), "Vault unavailable");
    Ok(json!({"root":folder.canonicalize()?}))
}

fn tools(allow: bool) -> Value {
    let schema = |name: &str, description: &str, required: &[&str]| {
        let fields = required
            .iter()
            .map(|key| (key.to_string(), json!({"type":"string"})))
            .collect::<serde_json::Map<_, _>>();
        json!({"name":name,"description":description,
            "inputSchema":{"type":"object","properties":fields,"required":required,"additionalProperties":false},
            "annotations":{"readOnlyHint":!name.starts_with("propose_"),"destructiveHint":false,"openWorldHint":false}})
    };
    let mut tools = vec![
        schema(
            "list_notes",
            "List Markdown paths in the selected Vault",
            &[],
        ),
        schema("read_note", "Read current note and its version", &["path"]),
        schema(
            "search_notes",
            "Search by file name and contents",
            &["query"],
        ),
        schema("backlinks", "Find links to this note", &["path"]),
        schema(
            "list_sources",
            "List HTML, CSS, JavaScript and JSON files of apps in the selected Vault",
            &[],
        ),
        schema(
            "read_source",
            "Read a source file of a Vault app and its version",
            &["path"],
        ),
        schema(
            "app_guide",
            "Rules and the note API for HTML apps stored in the Vault. Read before writing one.",
            &[],
        ),
    ];
    if allow {
        tools.push(schema("propose_patch","Submit complete replacement text for human review, using the version returned by read_note. Does not write the note.",&["path","version","text"]));
        tools.push(schema("propose_source","Submit the complete text of an HTML, CSS, JavaScript or JSON file of a Vault app for human review. Pass an empty version to create a file, or the version returned by read_source to replace one. Does not write the file.",&["path","version","text"]));
    }
    json!({"tools":tools})
}
fn tool_call(base: &Value, params: &Value, allow: bool) -> Result<Value> {
    let name = params["name"].as_str().context("expected tool name")?;
    let args = &params["arguments"];
    let field = |name: &str| args[name].as_str().context("expected string argument");
    let mut r = base.clone();
    // Only copy fields declared by this tool. The model cannot choose a root, operation or identity.
    r["op"] = match name {
        "list_notes" => json!("list"),
        "read_note" | "backlinks" => {
            r["path"] = json!(field("path")?);
            if name == "read_note" {
                json!("read")
            } else {
                json!("backlinks")
            }
        }
        "search_notes" => {
            r["query"] = json!(field("query")?);
            json!("search")
        }
        "list_sources" => json!("sourceList"),
        "read_source" => {
            r["path"] = json!(field("path")?);
            json!("sourceRead")
        }
        "app_guide" => return Ok(json!(sanukite::app_guide())),
        "propose_source" if allow => {
            let result = Vault::open(base)?.propose_source(
                field("path")?,
                field("version")?,
                field("text")?,
                "MCP",
            )?;
            return Ok(json!({"pending":true,"id":result["id"]}));
        }
        "propose_patch" if allow => {
            let result = Vault::open(base)?.propose(
                field("path")?,
                field("version")?,
                field("text")?,
                "MCP",
            )?;
            return Ok(json!({"pending":true,"id":result["id"]}));
        }
        _ => bail!("tool not authorized"),
    };
    execute(&r)
}
fn serve(base: Value, allow: bool) -> Result<()> {
    let v = Vault::open(&base)?;
    drop(v);
    let mut init = false;
    let mut indexed = false;
    let mut out = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line?;
        let req: Value = match serde_json::from_str(&line) {
            Ok(r) => r,
            Err(_) => {
                writeln!(
                    out,
                    "{}",
                    json!({"jsonrpc":"2.0","id":null,"error":{"code":-32700,"message":"Parse error"}})
                )?;
                out.flush()?;
                continue;
            }
        };
        if req.get("id").is_none() {
            continue;
        }
        let mut reply = json!({"jsonrpc":"2.0","id":req["id"]});
        let method = req["method"].as_str().unwrap_or("");
        let params = &req["params"];
        let result = match method {
            "initialize" => {
                init = true;
                let protocol = match params["protocolVersion"].as_str() {
                    Some(p @ ("2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25")) => p,
                    _ => "2025-11-25",
                };
                Some(
                    json!({"protocolVersion":protocol,"capabilities":{"tools":{"listChanged":false}},
                    "serverInfo":{"name":"sanukite","version":env!("CARGO_PKG_VERSION")}}),
                )
            }
            "ping" => Some(json!({})),
            "tools/list" if init => Some(tools(allow)),
            "tools/call" if init => {
                let result = (|| -> Result<Value> {
                    if !indexed
                        && matches!(params["name"].as_str(), Some("backlinks" | "search_notes"))
                    {
                        let mut index = base.clone();
                        index["op"] = json!("index");
                        execute(&index)?;
                        indexed = true;
                    }
                    tool_call(&base, params, allow)
                })();
                Some(match result {
                    Ok(data) => {
                        json!({"content":[{"type":"text","text":data.to_string()}],"isError":false})
                    }
                    Err(e) => {
                        json!({"content":[{"type":"text","text":e.to_string()}],"isError":true})
                    }
                })
            }
            _ => None,
        };
        if let Some(result) = result {
            reply["result"] = result
        } else {
            reply["error"] =
                json!({"code":-32601,"message":"Unsupported method or not initialized"});
        }
        writeln!(out, "{reply}")?;
        out.flush()?;
    }
    Ok(())
}
fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("register") if args.len() == 3 => {
            let dest = alias(&args[1])?;
            let path = fs::canonicalize(&args[2])?;
            ensure!(path.is_dir(), "Vault must be a directory");
            fs::create_dir_all(dest.parent().unwrap())?;
            let mut f = fs::File::create_new(dest)
                .context("Name unavailable. Unregister it explicitly to replace it.")?;
            f.write_all(&serde_json::to_vec(&path)?)?;
        }
        Some("unregister") if args.len() == 2 => fs::remove_file(alias(&args[1])?)?,
        Some("mcp")
            if (args.len() == 3 || args.len() == 4 && args[3] == "--allow-proposals")
                && args[1] == "--vault" =>
        {
            serve(vault(&args[2])?, args.len() == 4)?
        }
        Some("call") if args.len() == 1 => {
            // For scripts run by the local user only. Never relay untrusted input to this command.
            let request = std::io::read_to_string(io::stdin().lock())?;
            let result = sanukite::call(request);
            println!("{result}");
            if !serde_json::from_str::<Value>(&result)?["ok"]
                .as_bool()
                .unwrap_or(false)
            {
                std::process::exit(1);
            }
        }
        Some("isolation") if args.len() == 1 => {
            sanukite::check_isolation()?;
            println!("拡張を隔離して実行できます。");
        }
        _ => println!(
            "sanukite register NAME FOLDER\nsanukite unregister NAME\nsanukite mcp --vault NAME_OR_ABSOLUTE_PATH [--allow-proposals]\nsanukite call < request.json\nsanukite isolation"
        ),
    }
    Ok(())
}
