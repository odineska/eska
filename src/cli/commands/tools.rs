//! A discoverable JSON interface to existing metadata CLI operations, without a shell.

use std::{
    ffi::OsString,
    io::{self, Read, Write},
    path::Path,
    process::{Command, ExitCode},
    sync::atomic::AtomicBool,
    time::Duration,
};

use clap::{ArgAction, Args, Subcommand};
use eska_tool_runtime::{Component, QueryPolicy, capture_input, resolve};
use serde_json::{Value, json};

const LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Debug, Args)]
pub(in crate::cli) struct ToolArgs {
    #[command(subcommand)]
    command: ToolsCommand,
    #[arg(short, long, action = ArgAction::Help)]
    help: Option<bool>,
}

#[derive(Debug, Subcommand)]
enum ToolsCommand {
    List,
    Call {
        name: String,
        #[arg(long)]
        allow_write: bool,
    },
}

#[derive(Clone, Copy)]
enum Input {
    Text,
    Limit,
    Object,
}

impl Input {
    fn schema(self) -> Value {
        match self {
            Self::Text => json!({"type":"string","minLength":1}),
            Self::Limit => json!({"type":"integer","minimum":1,"maximum":500}),
            Self::Object => json!({"type":"object"}),
        }
    }

    fn accepts(self, value: &Value) -> bool {
        match self {
            Self::Text => value
                .as_str()
                .is_some_and(|s| !s.is_empty() && !s.contains('\0')),
            Self::Limit => value.as_u64().is_some_and(|n| (1..=500).contains(&n)),
            Self::Object => value.is_object(),
        }
    }
}

struct Field {
    key: &'static str,
    flag: Option<&'static str>,
    input: Input,
    required: bool,
}

const fn text(key: &'static str, flag: &'static str, required: bool) -> Field {
    Field {
        key,
        flag: Some(flag),
        input: Input::Text,
        required,
    }
}

const fn body(key: &'static str) -> Field {
    Field {
        key,
        flag: None,
        input: Input::Object,
        required: true,
    }
}

struct Tool {
    name: &'static str,
    description: &'static str,
    effect: &'static str,
    argv: &'static [&'static str],
    fields: &'static [Field],
    input_schema_from: Option<&'static str>,
}

const TOOLS: &[Tool] = &[
    Tool {
        name: "metadata.object_schema",
        description: "Discover allowed kinds and request schemas for a project or parent. Also works on a new scaffold.",
        effect: "read",
        argv: &["object-schema"],
        fields: &[
            text("project", "project", false),
            text("parent", "parent", false),
            text("kind", "kind", false),
        ],
        input_schema_from: None,
    },
    Tool {
        name: "metadata.list",
        description: "Find immediate metadata objects. Use result.objects[].id.objectId as the object ID and result.nextAfter for pagination.",
        effect: "read",
        argv: &["list"],
        fields: &[
            text("project", "project", false),
            text("parent", "parent", false),
            text("kind", "kind", false),
            text("search", "search", false),
            Field {
                key: "limit",
                flag: Some("limit"),
                input: Input::Limit,
                required: false,
            },
            text("after", "after", false),
        ],
        input_schema_from: None,
    },
    Tool {
        name: "metadata.inspect",
        description: "Read properties and editable fields of an object. Use the exact objectId returned by metadata.list.",
        effect: "read",
        argv: &["inspect"],
        fields: &[
            text("project", "project", false),
            text("objectId", "object", true),
        ],
        input_schema_from: None,
    },
    Tool {
        name: "metadata.create_preview",
        description: "Prepare creation without writing. Pass the request envelope from metadata.object_schema; a new scaffold needs Configuration before other objects.",
        effect: "preview",
        argv: &["create", "--input=-", "--dry-run", "--no-input"],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: Some("metadata.object_schema:result.requestSchemas.create"),
    },
    Tool {
        name: "metadata.create_apply",
        description: "Create an object from the full, unmodified response of metadata.create_preview. Requires --allow-write and caller approval.",
        effect: "write",
        argv: &["create", "--plan=-", "--no-input"],
        fields: &[text("project", "project", false), body("plan")],
        input_schema_from: None,
    },
];

impl Tool {
    fn descriptor(&self) -> Value {
        let properties: serde_json::Map<_, _> = self
            .fields
            .iter()
            .map(|field| (field.key.to_owned(), field.input.schema()))
            .collect();
        let required: Vec<_> = self
            .fields
            .iter()
            .filter(|field| field.required)
            .map(|field| field.key)
            .collect();
        json!({
            "name": self.name, "description": self.description, "effect": self.effect,
            "inputSchema": {"type":"object","properties":properties,"required":required,"additionalProperties":false},
            "inputSchemaFrom":self.input_schema_from,
            "requiresAllowWrite":self.effect == "write",
        })
    }

    fn execute(&self, project_dir: &Path, input: &Value) -> Result<Value, Value> {
        let args = input
            .as_object()
            .ok_or_else(|| error("invalid_arguments", json!({"expected":"object"})))?;
        for key in args.keys() {
            if !self.fields.iter().any(|field| field.key == key) {
                return Err(error("unknown_field", json!({"field":key})));
            }
        }
        let mut flags = Vec::new();
        let mut payload = Vec::new();
        for field in self.fields {
            if let Some(value) = args.get(field.key) {
                if !field.input.accepts(value) {
                    return Err(error(
                        "invalid_field",
                        json!({"field":field.key,"expected":field.input.schema()}),
                    ));
                }
                if let Some(flag) = field.flag {
                    let part = value
                        .as_str()
                        .map_or_else(|| value.to_string(), ToOwned::to_owned);
                    flags.push(format!("--{flag}={part}"));
                } else {
                    payload = serde_json::to_vec(value)
                        .map_err(|_| error("invalid_arguments", json!({})))?;
                }
            } else if field.required {
                return Err(error("missing_field", json!({"field":field.key})));
            }
        }
        let component = Component::Project;
        let binary = resolve(component)
            .map_err(|e| error(e.code(), json!({"component":component.name()})))?;
        let mut location = OsString::from("--project-dir=");
        location.push(project_dir);
        let mut command = Command::new(binary);
        command
            .arg(location)
            .arg("metadata")
            .args(self.argv)
            .arg("--format=json")
            .args(flags);
        let policy = QueryPolicy {
            timeout: Duration::from_secs(120),
            output_limit: LIMIT,
            cancellation_grace: Duration::from_secs(2),
        };
        let output = capture_input(
            component,
            &mut command,
            payload,
            policy,
            &AtomicBool::new(false),
            &AtomicBool::new(false),
        )
        .map_err(|e| {
            error(
                e.code(),
                json!({"component":component.name(),"writeOutcomeUnknown":self.effect=="write"}),
            )
        })?;
        let invalid = || {
            error(
                "invalid_backend_response",
                json!({"writeOutcomeUnknown":self.effect=="write"}),
            )
        };
        let response: Value = serde_json::from_slice(&output.stdout).map_err(|_| invalid())?;
        if response["schema_version"] != 1
            || output.status.success() != response.get("result").is_some()
            || output.status.success() == response.get("error").is_some()
        {
            return Err(invalid());
        }
        Ok(response)
    }
}

fn error(kind: &str, details: Value) -> Value {
    let mut reply = json!({"schema_version":1,"error":{"kind":kind}});
    reply["error"]["details"] = details;
    reply
}

fn input() -> Result<Value, Value> {
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| error("input_unreadable", json!({})))?;
    if bytes.len() as u64 > LIMIT {
        return Err(error("input_too_large", json!({"limitBytes":LIMIT})));
    }
    serde_json::from_slice(&bytes)
        .map_err(|e| error("invalid_json", json!({"line":e.line(),"column":e.column()})))
}

impl ToolArgs {
    pub(super) fn run(&self, project_dir: &Path) -> ExitCode {
        let reply = match &self.command {
            ToolsCommand::List => Ok(json!({
                "schema_version":1,
                "result":{"tools":TOOLS.iter().map(Tool::descriptor).collect::<Vec<_>>(),
                          "transport":"json-stdin-stdout","inputLimitBytes":LIMIT}
            })),
            ToolsCommand::Call { name, allow_write } => TOOLS
                .iter()
                .find(|tool| tool.name == name)
                .ok_or_else(|| error("unknown_tool", json!({"name":name})))
                .and_then(|tool| {
                    if tool.effect == "write" && !allow_write {
                        return Err(error(
                            "write_flag_required",
                            json!({"flag":"--allow-write"}),
                        ));
                    }
                    tool.execute(project_dir, &input()?)
                }),
        }
        .unwrap_or_else(std::convert::identity);
        let mut out = io::stdout().lock();
        let written = serde_json::to_writer(&mut out, &reply)
            .map_err(io::Error::other)
            .and_then(|()| out.write_all(b"\n"));
        if written.is_ok() && reply.get("error").is_none() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        }
    }
}
