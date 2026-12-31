//! A discoverable JSON interface to existing metadata CLI operations, without a shell.

mod form_properties;
mod form_schema;
mod project_new;
mod role_rights;
mod spreadsheet;
mod workflow;

use std::{
    ffi::OsString,
    io::{self, Read, Write},
    path::Path,
    process::{Command, ExitCode},
    sync::atomic::AtomicBool,
    time::Duration,
};

use clap::{ArgAction, Args, Subcommand, ValueEnum};
use eska_presentation::arguments::project::metadata::{CreationKind, qualified_attribute};
use eska_tool_runtime::{Component, QueryPolicy, capture_input, resolve};
use serde_json::{Value, json};

const LIMIT: u64 = eska_presentation::arguments::project::metadata::form_properties::INPUT_LIMIT;
const POLICY: QueryPolicy = QueryPolicy {
    timeout: Duration::from_secs(120),
    output_limit: LIMIT,
    cancellation_grace: Duration::from_secs(2),
};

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
    CreationKind,
    Flag,
    ProjectName,
    Limit,
    Object,
    FormSections,
    FormTypeOwner,
}

impl Input {
    fn schema(self) -> Value {
        match self {
            Self::Text => json!({"type":"string","minLength":1}),
            Self::Flag => json!({"type":"boolean","default":false}),
            Self::CreationKind => json!({"type":"string","enum":CreationKind::value_variants()
                .iter().filter_map(ValueEnum::to_possible_value)
                .map(|value| value.get_name().to_owned()).collect::<Vec<_>>()}),
            Self::ProjectName => {
                json!({"type":"string","minLength":1,"maxLength":64,"pattern":r"^[\p{L}\p{N}_][\p{L}\p{N}_-]*$"})
            }
            Self::Limit => json!({"type":"integer","minimum":1,"maximum":500}),
            Self::Object => json!({"type":"object"}),
            Self::FormSections => json!({
                "type":"array","minItems":1,"maxItems":1,"uniqueItems":true,
                "items":{"type":"string","enum":[form_schema::SECTION]}
            }),
            Self::FormTypeOwner => form_schema::owner_schema(),
        }
    }

    fn accepts(self, value: &Value) -> bool {
        match self {
            Self::Flag => value.is_boolean(),
            Self::Text => value
                .as_str()
                .is_some_and(|s| !s.is_empty() && !s.contains('\0')),
            Self::CreationKind => value
                .as_str()
                .is_some_and(|s| CreationKind::from_str(s, false).is_ok()),
            Self::ProjectName => value.as_str().is_some_and(|s| {
                let mut chars = s.chars();
                chars
                    .next()
                    .is_some_and(|first| first.is_alphanumeric() || first == '_')
                    && chars.clone().count() < 64
                    && chars.all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-'))
            }),
            Self::Limit => value.as_u64().is_some_and(|n| (1..=500).contains(&n)),
            Self::Object => value.is_object(),
            Self::FormSections => matches!(
                value.as_array().map(Vec::as_slice),
                Some([section]) if section == form_schema::SECTION
            ),
            Self::FormTypeOwner => value.as_str().is_some_and(form_schema::valid_owner),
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
    discovery_from: Option<&'static str>,
}

const PROPERTY_DISCOVERY: &str = "metadata.inspect:result.editing.fields[].discovery";
const DOCUMENT_FORM_DISCOVERY: &str = "metadata.object_schema:result.documentFormWizard";

const TOOLS: &[Tool] = &[
    Tool {
        name: project_new::NAME,
        description: "Create a standalone configuration scaffold in a new child directory of --project-dir. Workspace enrollment is refused before writing. Never retry automatically. On success use result.root as --project-dir and create Configuration first.",
        effect: "write",
        argv: &["new", "--type=configuration", "--standalone-only"],
        fields: &[
            Field {
                key: "name",
                flag: None,
                input: Input::ProjectName,
                required: true,
            },
            text("platformVersion", "platform-version", false),
        ],
        input_schema_from: None,
        discovery_from: None,
    },
    Tool {
        name: "metadata.object_schema",
        description: "Discover allowedKinds for this project or parent, including a new scaffold. The create schema enum is syntax only. Pass a kindOptions.key for allowedProperties, propertyScope and xmlContext. For create-module pass the owner ID as parent and check moduleRoles for missing roles. For document form presets pass the document ID as parent and kind=form. Check documentFormWizard.presets[].supported and requestSchemas before preview.",
        effect: "read",
        argv: &["metadata", "object-schema"],
        fields: &[
            text("project", "project", false),
            text("parent", "parent", false),
            text("kind", "kind", false),
        ],
        input_schema_from: None,
        discovery_from: Some(DOCUMENT_FORM_DISCOVERY),
    },
    Tool {
        name: "metadata.create_schema",
        description: "Inspect child creation choices and xmlContext. For an information register or accumulation register, omit kind and pass allKinds:true to discover availableKinds. Choose an explicit kind and use only its kindOptions[].typeSet index into typeSets, resolving referenceIds via referencesById. Without either selector only resource is returned. For accumulation fields use metadata.add_preview with requestSchemas.add for an explicit kind. With allKinds use add for a dimension and addAttribute for an attribute. For a catalog, document or its existing tabular section, pass kind=attribute and check requestSchemas.add for qualified strings and numbers. Use metadata.object_schema for structural create requests.",
        effect: "read",
        argv: &["metadata", "create-schema"],
        fields: &[
            text("project", "project", false),
            text("owner", "owner", true),
            Field {
                key: "kind",
                flag: Some("kind"),
                input: Input::CreationKind,
                required: false,
            },
            Field {
                key: "allKinds",
                flag: Some("all-kinds"),
                input: Input::Flag,
                required: false,
            },
        ],
        input_schema_from: None,
        discovery_from: None,
    },
    Tool {
        name: "metadata.list",
        description: "Find immediate metadata objects. Use result.objects[].id.objectId as the object ID and result.nextAfter for pagination.",
        effect: "read",
        argv: &["metadata", "list"],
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
        discovery_from: None,
    },
    Tool {
        name: "metadata.inspect",
        description: "Read properties, per-field change discovery and requestSchemas of an object. Set omitChildren:true to omit the children member without enumerating it; page child objects separately with metadata.list. Use the exact objectId returned by metadata.list. Stop if editing.fields[].discovery is unavailable; do not infer change kinds from editor kinds.",
        effect: "read",
        argv: &["metadata", "inspect"],
        fields: &[
            text("project", "project", false),
            text("objectId", "object", true),
            Field {
                key: "omitChildren",
                flag: Some("omit-children"),
                input: Input::Flag,
                required: false,
            },
        ],
        input_schema_from: None,
        discovery_from: Some(PROPERTY_DISCOVERY),
    },
    Tool {
        name: "metadata.property_choices",
        description: "Get candidates for an editable reference, list or typed value. Use the field discovery arguments and exact path from metadata.inspect; typed values require the selected type key.",
        effect: "read",
        argv: &["metadata", "choices", "-"],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: Some("metadata.inspect:result.editing.requestSchemas.choices"),
        discovery_from: Some(PROPERTY_DISCOVERY),
    },
    Tool {
        name: "metadata.property_types",
        description: "Get allowed semantic type keys for an editable data type, type list or typed value when advertised by field discovery. Use its arguments and exact path from metadata.inspect.",
        effect: "read",
        argv: &["metadata", "types", "-"],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: Some("metadata.inspect:result.editing.requestSchemas.types"),
        discovery_from: Some(PROPERTY_DISCOVERY),
    },
    Tool {
        name: workflow::PROPERTY.preview,
        description: "Validate a property change without writing. Build the request from metadata.inspect requestSchemas.change and the field discovery; preserve its snapshot and contextSnapshot dependencies.",
        effect: "preview",
        argv: &["metadata", "check", "-"],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: Some("metadata.inspect:result.editing.requestSchemas.change"),
        discovery_from: Some(PROPERTY_DISCOVERY),
    },
    Tool {
        name: workflow::PROPERTY.apply,
        description: "Apply the same reviewed property request using its original snapshots. Requires --allow-write and caller approval.",
        effect: "write",
        argv: &["metadata", "apply", "-"],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: Some("metadata.inspect:result.editing.requestSchemas.change"),
        discovery_from: Some(PROPERTY_DISCOVERY),
    },
    Tool {
        name: form_schema::NAME,
        description: "Inspect a managed form. Omit both selectors for full discovery. Use sections [\"nodes\"] to verify state or typeOwnerId from metadata.list for one catalog or document's type choices. Preserve unverified_property fields. Check writable and the target's catalog, then preview the exact operation. Do not infer enum choices from an empty values list. Writable is a hint, never approval.",
        effect: "read",
        argv: &["metadata", "form-schema"],
        fields: &[
            text("project", "project", false),
            text("formId", "form", true),
            Field {
                key: "sections",
                flag: Some("section"),
                input: Input::FormSections,
                required: false,
            },
            Field {
                key: "typeOwnerId",
                flag: Some("type-owner"),
                input: Input::FormTypeOwner,
                required: false,
            },
        ],
        input_schema_from: None,
        discovery_from: None,
    },
    Tool {
        name: workflow::FORM.preview,
        description: "Preview managed form operations without writing. Use the schemaVersion 1 form edit request and the snapshot from metadata.form_schema.",
        effect: "preview",
        argv: &[
            "metadata",
            "form-edit",
            "--input=-",
            "--dry-run",
            "--no-input",
        ],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: Some("metadata.form_schema:result"),
        discovery_from: None,
    },
    Tool {
        name: workflow::FORM.apply,
        description: "Apply the full, unmodified response from metadata.form_preview. Requires --allow-write and caller approval.",
        effect: "write",
        argv: &["metadata", "form-edit", "--plan=-", "--no-input"],
        fields: &[text("project", "project", false), body("plan")],
        input_schema_from: None,
        discovery_from: None,
    },
    Tool {
        name: workflow::ADD.preview,
        description: "Preview an accumulation register dimension or attribute (one reference, date with fractions=date, boolean without qualifiers, or number with digits=15, fractionDigits=2 and nonNegative=false as offered by the schema), or a qualified string or number in a catalog or document owned by the configuration, including a column in an existing tabular section. Pass the full schemaVersion 1 envelope from metadata.create_schema for the explicit kind. Follow requestSchemas.add and supply every qualifier. Stop if the schema is missing.",
        effect: "preview",
        argv: &["metadata", "add", "--input=-", "--dry-run", "--no-input"],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: Some("metadata.create_schema:result.requestSchemas.add"),
        discovery_from: None,
    },
    Tool {
        name: workflow::ADD.apply,
        description: "Add the reviewed field in the same project using the full, unmodified metadata.add_preview response. Requires --allow-write and caller approval.",
        effect: "write",
        argv: &["metadata", "add", "--plan=-", "--no-input"],
        fields: &[text("project", "project", false), body("plan")],
        input_schema_from: None,
        discovery_from: None,
    },
    Tool {
        name: workflow::CREATE.preview,
        description: "Prepare creation without writing. Pass the request envelope from metadata.object_schema. A new scaffold needs Configuration first. For create-module use the same parent ID as owner and a role from moduleRoles, even if operations omits create-module. For create-document-form use only the returned schema, preset field keys and exact defaultForm as expectedDefault. Stop if the backend omits the schema.",
        effect: "preview",
        argv: &["metadata", "create", "--input=-", "--dry-run", "--no-input"],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: Some("metadata.object_schema:result.requestSchemas.create"),
        discovery_from: Some(DOCUMENT_FORM_DISCOVERY),
    },
    Tool {
        name: workflow::CREATE.apply,
        description: "Create an object or missing module from the full, unmodified response of metadata.create_preview, including both prepared snapshots. Requires --allow-write and caller approval.",
        effect: "write",
        argv: &["metadata", "create", "--plan=-", "--no-input"],
        fields: &[text("project", "project", false), body("plan")],
        input_schema_from: None,
        discovery_from: None,
    },
    Tool {
        name: form_properties::NAME,
        description: "Read the property catalog of one managed form target or node kind. An exact (source, name) filter narrows only the catalog. Check the current target, permissions and context before preview. No type list or write authorization.",
        effect: "read",
        argv: &["metadata", "form-properties", "--input=-"],
        fields: &[],
        input_schema_from: None,
        discovery_from: None,
    },
    Tool {
        name: role_rights::READ,
        description: "Read one role/object pair, direct rights and dependency rules. Use both IDs from metadata.list. No effective access or RLS text.",
        effect: "read",
        argv: &["metadata", "role-rights", "--discovery-version=1"],
        fields: &[
            text("project", "project", false),
            text("objectId", "object", true),
            text("roleId", "role", true),
        ],
        input_schema_from: None,
        discovery_from: None,
    },
    Tool {
        name: workflow::ROLE_RIGHTS.preview,
        description: "Preview explicit changes for that pair. No automatic grants or revocations. Restricted rights cannot be changed.",
        effect: "preview",
        argv: &[
            "metadata",
            "role-rights-preview",
            "-",
            "--discovery-version=1",
        ],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: Some("metadata.role_rights:result.discovery.requestSchemas.preview"),
        discovery_from: None,
    },
    Tool {
        name: workflow::ROLE_RIGHTS.apply,
        description: "After approval send the original preview request plus its outputSnapshot. Re-read the pair after success. Never retry automatically.",
        effect: "write",
        argv: &[
            "metadata",
            "role-rights-apply",
            "-",
            "--discovery-version=1",
        ],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: Some("metadata.role_rights:result.discovery.requestSchemas.apply"),
        discovery_from: None,
    },
    Tool {
        name: spreadsheet::READ,
        description: "Read a registered spreadsheet by objectId from metadata.list. Start with overview; page semantic views using snapshot and nextOffset. Search or select an inclusive zero-based range. No raw XML.",
        effect: "read",
        argv: &["metadata", "spreadsheet-read", "-"],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: None,
        discovery_from: Some("metadata.list"),
    },
    Tool {
        name: spreadsheet::COMPARE,
        description: "Compare two declared spreadsheet template IDs in one project. Read-only supported semantic projection: content, format, geometry, areas and merges. Overview first; page cells/rows/columnSets with both exact snapshots. Not a print comparison.",
        effect: "read",
        argv: &["metadata", "spreadsheet-compare", "-"],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: None,
        discovery_from: Some("metadata.list"),
    },
    Tool {
        name: spreadsheet::PREVIEW,
        description: "Preview text, format, insertCells, defineStyles, configureGeometry, editRegions or defineDrawings; use exact requestSchemas in spreadsheet_read overview. No writes.",
        effect: "preview",
        argv: &["metadata", "spreadsheet-preview", "-"],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: Some("metadata.spreadsheet_read:result.requestSchemas.preview"),
        discovery_from: Some("metadata.spreadsheet_read"),
    },
    Tool {
        name: spreadsheet::APPLY,
        description: "Apply the same preview request plus outputSnapshot after approval. Requires --allow-write. Never auto-retry; reread resultSnapshot.",
        effect: "write",
        argv: &["metadata", "spreadsheet-apply", "-"],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: Some("metadata.spreadsheet_read:result.requestSchemas.apply"),
        discovery_from: Some("metadata.spreadsheet_read"),
    },
    Tool {
        name: spreadsheet::CREATE_PREVIEW,
        description: "Preview a new blank spreadsheet template (own configuration XML 2.20). Parent null for common; document/report/data-processor objectId otherwise. No source file.",
        effect: "preview",
        argv: &["metadata", "spreadsheet-create-preview", "-"],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: None,
        discovery_from: None,
    },
    Tool {
        name: spreadsheet::CREATE_APPLY,
        description: "Create the reviewed blank spreadsheet with the same spec and prepared plan. Requires --allow-write and approval.",
        effect: "write",
        argv: &["metadata", "spreadsheet-create-apply", "-"],
        fields: &[text("project", "project", false), body("request")],
        input_schema_from: None,
        discovery_from: Some("metadata.spreadsheet_create_preview"),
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
        let mut descriptor = json!({
            "name": self.name, "description": self.description, "effect": self.effect,
            "inputSchema": {"type":"object","properties":properties,"required":required,"additionalProperties":false},
            "inputSchemaFrom":self.input_schema_from,
            "requiresAllowWrite":self.effect == "write",
        });
        if let Some(source) = self.discovery_from {
            descriptor["discoveryFrom"] = json!(source);
        }
        if self.name == workflow::CREATE.preview {
            descriptor["discoveryFromByOperation"] = json!({
                "create-document-form": DOCUMENT_FORM_DISCOVERY,
                "create-module": "metadata.object_schema:result.moduleRoles"
            });
        }
        workflow::describe(self.name, &mut descriptor);
        if spreadsheet::handles(self.name) {
            spreadsheet::describe(self.name, &mut descriptor);
        }
        if self.name == project_new::NAME {
            project_new::describe(&mut descriptor);
        }
        if self.name == form_schema::NAME {
            form_schema::describe(&mut descriptor);
        }
        if self.name == form_properties::NAME {
            form_properties::describe(&mut descriptor);
        }
        if self.name == "metadata.create_schema" {
            descriptor["inputSchema"]["if"] = json!({
                "required":["allKinds"], "properties":{"allKinds":{"const":true}}
            });
            descriptor["inputSchema"]["then"] = json!({
                "not":{"required":["kind"]},
                "properties":{"owner":{"pattern":"^(information-register|accumulation-register):[^/]+$"}}
            });
        }
        descriptor
    }

    fn arguments(&self, input: &mut Value) -> Result<(Vec<String>, Vec<u8>), Value> {
        let args = input
            .as_object_mut()
            .ok_or_else(|| error("invalid_arguments", json!({"expected":"object"})))?;
        for key in args.keys() {
            if !self.fields.iter().any(|field| field.key == key) {
                return Err(error("unknown_field", json!({"field":key})));
            }
        }
        let mut flags = Vec::new();
        let mut payload = Vec::new();
        for field in self.fields {
            if let Some(value) = args.get_mut(field.key) {
                if !field.input.accepts(value) {
                    return Err(error(
                        "invalid_field",
                        json!({"field":field.key,"expected":field.input.schema()}),
                    ));
                }
                if let Some(flag) = field.flag {
                    if matches!(field.input, Input::FormSections) {
                        flags.push(format!("--{flag}={}", form_schema::SECTION));
                        continue;
                    }
                    if matches!(field.input, Input::Flag) {
                        if value.as_bool() == Some(true) {
                            flags.push(format!("--{flag}"));
                        }
                        continue;
                    }
                    let part = value
                        .as_str()
                        .map_or_else(|| value.to_string(), ToOwned::to_owned);
                    flags.push(format!("--{flag}={part}"));
                } else if matches!(field.input, Input::ProjectName) {
                    flags.push(
                        value
                            .as_str()
                            .ok_or_else(|| error("invalid_arguments", json!({})))?
                            .to_owned(),
                    );
                } else {
                    if is_add(self.name) {
                        route_add(field.key, value)?;
                    }
                    payload = serde_json::to_vec(value)
                        .map_err(|_| error("invalid_arguments", json!({})))?;
                }
            } else if field.required {
                return Err(error("missing_field", json!({"field":field.key})));
            }
        }
        if self.name == form_schema::NAME
            && args.contains_key("sections")
            && args.contains_key("typeOwnerId")
        {
            return Err(error(
                "invalid_field",
                json!({"field":"typeOwnerId","conflictsWith":"sections"}),
            ));
        }
        if self.name == "metadata.create_schema" && input["allKinds"] == true {
            validate_register_request(input)?;
        }
        if role_rights::handles(self.name) {
            role_rights::validate_input(self.name, input, payload.len())?;
        }
        Ok((flags, payload))
    }

    // Select only fixed commands. The component parses the typed request and rechecks
    // the role and both snapshots under its write guard.
    fn backend_argv(&self, input: &Value) -> Result<&'static [&'static str], Value> {
        if self.name == workflow::CREATE.preview
            && input["request"]["request"]["operation"] == "create-module"
        {
            return Ok(&[
                "metadata",
                "create-module",
                "--input=-",
                "--dry-run",
                "--no-input",
            ]);
        }
        if self.name == workflow::CREATE.apply {
            let result = &input["plan"]["result"];
            let request = &result["prepared"]["request"];
            if result["operation"] == "create-module" || request["operation"] == "create-module" {
                if result["operation"] != request["operation"]
                    || result["objectId"] != request["owner"]
                {
                    return Err(error(
                        "object_input_invalid",
                        json!({"field":"plan","reason":"invalid_result"}),
                    ));
                }
                return Ok(&["metadata", "create-module", "--plan=-", "--no-input"]);
            }
        }
        Ok(self.argv)
    }

    fn execute(&self, project_dir: &Path, mut input: Value) -> Result<Value, Value> {
        let (flags, payload) = if self.name == form_properties::NAME {
            form_properties::arguments(&mut input)?
        } else {
            self.arguments(&mut input)?
        };
        let argv = self.backend_argv(&input)?;
        let component = Component::Project;
        let binary = resolve(component)
            .map_err(|e| error(e.code(), json!({"component":component.name()})))?;
        let mut location = OsString::from("--project-dir=");
        location.push(project_dir);
        let mut command = Command::new(binary);
        command
            .arg(location)
            .args(argv)
            .arg("--format=json")
            .args(flags);
        let output = capture_input(
            component,
            &mut command,
            payload,
            POLICY,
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
        let scoped_types = self.name == form_schema::NAME && input.get("typeOwnerId").is_some();
        if scoped_types && output.status.code() == Some(2) {
            return Err(error(
                "component_incompatible",
                json!({"component":component.name(),"reason":"unsupported_option",
                       "option":"--type-owner","writeOutcomeUnknown":false}),
            ));
        }
        let rights = role_rights::handles(self.name);
        let sheet = spreadsheet::handles(self.name);
        if sheet && output.status.code() == Some(2) {
            return Err(error(
                "component_incompatible",
                json!({"component":component.name(),"reason":"unsupported_spreadsheet_tool","writeOutcomeUnknown":false}),
            ));
        }
        let unique = self.name == form_properties::NAME
            || self.name == project_new::NAME
            || rights
            || sheet
            || scoped_types
            || is_add(self.name);
        let response: Value = if unique {
            eska_presentation::json::parse_unique(&output.stdout)
        } else {
            serde_json::from_slice(&output.stdout)
        }
        .map_err(|_| invalid())?;
        if self.name == project_new::NAME {
            return project_new::reply(&response, output.status.code()).ok_or_else(invalid);
        }
        if response["schema_version"] != 1
            || output.status.success() != response.get("result").is_some()
            || output.status.success() == response.get("error").is_some()
        {
            return Err(invalid());
        }
        if self.name == form_schema::NAME
            && (input.get("sections").is_some() || scoped_types)
            && output.status.success()
            && !form_schema::valid_projection(&response, &input)
        {
            return Err(invalid());
        }
        if self.name == form_properties::NAME && !form_properties::valid_response(&response, &input)
        {
            return Err(invalid());
        }
        if rights
            && (!matches!(output.status.code(), Some(0 | 1))
                || !role_rights::valid_response(self.name, &response, &input))
        {
            return Err(invalid());
        }
        if sheet && !spreadsheet::valid_response(self.name, &response, &input) {
            return Err(invalid());
        }
        Ok(response)
    }
}

fn is_add(tool: &str) -> bool {
    tool == workflow::ADD.preview || tool == workflow::ADD.apply
}

fn route_add(field: &str, body: &mut Value) -> Result<(), Value> {
    let request = qualified_attribute::request(field, body);
    if body.get(qualified_attribute::VERSION_FIELD).is_none() {
        if matches!(request["kind"].as_str(), Some("dimension" | "attribute"))
            && request["owner"].as_str().is_some_and(|owner| {
                owner.starts_with("accumulation-register:") && !owner.contains('/')
            })
        {
            return Ok(());
        }
        if qualified_attribute::matches_request(request) {
            body[qualified_attribute::VERSION_FIELD] = json!(qualified_attribute::VERSION);
            return Ok(());
        }
    }
    Err(error(
        "creation_input_invalid",
        json!({"field":field,"reason":"invalid_request"}),
    ))
}

fn validate_register_request(input: &Value) -> Result<(), Value> {
    if input.get("kind").is_some() {
        return Err(error(
            "invalid_field",
            json!({"field":"kind","conflictsWith":"allKinds"}),
        ));
    }
    if !input["owner"]
        .as_str()
        .and_then(|id| id.split_once(':'))
        .is_some_and(|(kind, name)| {
            matches!(kind, "information-register" | "accumulation-register")
                && !name.is_empty()
                && !name.contains('/')
        })
    {
        return Err(error(
            "invalid_field",
            json!({"field":"owner","expected":"information-register or accumulation-register"}),
        ));
    }
    Ok(())
}

fn error(kind: &str, details: Value) -> Value {
    let mut reply = json!({"schema_version":1,"error":{"kind":kind}});
    reply["error"]["details"] = details;
    reply
}

fn input(tool: &str) -> Result<Value, Value> {
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| error("input_unreadable", json!({})))?;
    if bytes.len() as u64 > LIMIT {
        return Err(error("input_too_large", json!({"limitBytes":LIMIT})));
    }
    if tool == form_properties::NAME {
        return eska_presentation::arguments::project::metadata::form_properties::decode(&bytes)
            .map_err(form_properties::envelope);
    }
    let parsed = if role_rights::handles(tool)
        || spreadsheet::handles(tool)
        || tool == project_new::NAME
        || is_add(tool)
    {
        eska_presentation::json::parse_unique(&bytes)
    } else if tool == form_schema::NAME && bytes.trim_ascii_start().starts_with(b"{") {
        form_schema::parse_fields(&bytes)
    } else {
        serde_json::from_slice(&bytes)
    };
    parsed.map_err(|e| error("invalid_json", json!({"line":e.line(),"column":e.column()})))
}

impl ToolArgs {
    pub(in crate::cli) fn run(&self, project_dir: &Path) -> ExitCode {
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
                    tool.execute(project_dir, input(tool.name)?)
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
