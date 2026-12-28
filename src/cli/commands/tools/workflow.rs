//! Static discovery for existing metadata calls. Listing cannot negotiate with the component.

mod schema;
pub(super) use schema::error as error_schema;

use eska_presentation::arguments::project::metadata::{
    AUTHORING_PLAN_LIMIT_BYTES, FormSchemaSection, REQUEST_LIMIT_BYTES,
};
use serde_json::{Value, json};

use super::{LIMIT, POLICY, form_schema, role_rights};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Add,
    Create,
    Form,
    Property,
    RoleRights,
}

pub(super) struct Pair {
    pub(super) preview: &'static str,
    pub(super) apply: &'static str,
    family: Family,
}

pub(super) const ADD: Pair = Pair {
    preview: "metadata.add_preview",
    apply: "metadata.add_apply",
    family: Family::Add,
};
pub(super) const CREATE: Pair = Pair {
    preview: "metadata.create_preview",
    apply: "metadata.create_apply",
    family: Family::Create,
};
const CREATE_OPERATIONS: [&str; 3] = ["create", "create-document-form", "create-module"];
pub(super) const FORM: Pair = Pair {
    preview: "metadata.form_preview",
    apply: "metadata.form_apply",
    family: Family::Form,
};
pub(super) const PROPERTY: Pair = Pair {
    preview: "metadata.property_preview",
    apply: "metadata.property_apply",
    family: Family::Property,
};
pub(super) const ROLE_RIGHTS: Pair = Pair {
    preview: "metadata.role_rights_preview",
    apply: "metadata.role_rights_apply",
    family: Family::RoleRights,
};

pub(super) fn describe(name: &str, descriptor: &mut Value) {
    if name == role_rights::READ {
        descriptor["limits"] = limits();
        descriptor["outputSchema"] = role_rights::schema::success(true);
        descriptor["errorSchema"] = role_rights::schema::error();
        descriptor["outcomes"] = outcomes(Family::RoleRights, false);
        descriptor["outcomes"]["success"]["nextAction"] = json!("reviewState");
        return;
    }
    let Some(pair) = [CREATE, FORM, PROPERTY, ADD, ROLE_RIGHTS]
        .into_iter()
        .find(|pair| name == pair.preview || name == pair.apply)
    else {
        return;
    };
    let apply = name == pair.apply;
    let plan = apply && pair.family.uses_plan();
    let rights = pair.family == Family::RoleRights;
    if name == CREATE.preview {
        for operation in CREATE_OPERATIONS {
            descriptor["inputSchemaFromByOperation"][operation] = json!(format!(
                "metadata.object_schema:result.requestSchemas.{operation}"
            ));
        }
    }
    descriptor["workflow"] = json!({
        "version":if rights {2} else {1}, "backendNegotiated":false,
        "previewTool":pair.preview, "applyTool":pair.apply, "sameProject":true,
        "previewInput":pair.family.preview_input(),
        "applyInput":pair.family.apply_input(),
        "applyGuard":{"flag":"--allow-write","approval":"callerRequired"}
    });
    if rights {
        descriptor["workflow"]["applyGuard"]["requireChanged"] = json!(true);
    }
    let mut bounds = limits();
    bounds["backendInputField"] = json!(if plan { "plan" } else { "request" });
    bounds["backendInputBytes"] = json!(if plan && pair.family != Family::Add {
        AUTHORING_PLAN_LIMIT_BYTES
    } else {
        REQUEST_LIMIT_BYTES
    });
    descriptor["limits"] = bounds;
    descriptor["outputSchema"] = schema::success(pair.family, apply);
    descriptor["errorSchema"] = if rights {
        role_rights::schema::error()
    } else {
        schema::error()
    };
    descriptor["outcomes"] = outcomes(pair.family, apply);
}

fn limits() -> Value {
    json!({
        "stdinBytes":LIMIT,
        "backendOutputBytesPerStream":POLICY.output_limit,
        "backendTimeoutSeconds":POLICY.timeout.as_secs(),
        "backendCancellationGraceSeconds":POLICY.cancellation_grace.as_secs()
    })
}

impl Family {
    const fn uses_plan(self) -> bool {
        matches!(self, Self::Add | Self::Create | Self::Form)
    }

    fn preview_input(self) -> Value {
        let (tool, pointer, snapshots) = match self {
            Self::Add => (
                "metadata.create_schema",
                "/result/requestSchemas/add",
                json!([{"from":"/result/snapshot","to":"/request/snapshot"}]),
            ),
            Self::Create => (
                "metadata.object_schema",
                "/result/requestSchemas/create",
                json!([]),
            ),
            Self::Form => (
                form_schema::NAME,
                "/result/requestSchemas/form-edit",
                json!([
                    {"from":"/result/snapshot","to":"/request/snapshot"}
                ]),
            ),
            Self::Property => (
                "metadata.inspect",
                "/result/editing/requestSchemas/change",
                json!([
                    {"from":"/result/editing/snapshot","to":"/snapshot"},
                    {"from":"/result/editing/contextSnapshot","to":"/contextSnapshot",
                     "requiredWhenField":"/discovery/contextSnapshotRequired"}
                ]),
            ),
            Self::RoleRights => (
                role_rights::READ,
                "/result/discovery/requestSchemas/preview",
                json!([{"from":"/result/snapshot","to":"/snapshot"}]),
            ),
        };
        let mut input = json!({"field":"request","schemaFrom":{"tool":tool,"pointer":pointer},"snapshots":snapshots});
        if self == Self::Form {
            input["splitDiscovery"] = form_discovery(pointer);
        }
        if self == Self::Create {
            for operation in CREATE_OPERATIONS {
                input["schemaFromByOperation"][operation] =
                    json!({"tool":tool,"pointer":format!("/result/requestSchemas/{operation}")});
            }
        }
        if self == Self::Property {
            input["fieldsFrom"] = json!("/result/editing/fields");
        }
        input
    }

    fn apply_input(self) -> Value {
        if self.uses_plan() {
            return json!({"field":"plan","source":"fullPreviewResponse","pointer":""});
        }
        let mut input =
            json!({"field":"request","source":"originalPreviewInput","pointer":"/request"});
        if self == Self::RoleRights {
            input["schemaFrom"] = json!({
                "tool":role_rights::READ,"pointer":"/result/discovery/requestSchemas/apply"
            });
            input["copyFromPreviewResponse"] = json!([
                {"from":"/result/outputSnapshot","to":"/outputSnapshot"}
            ]);
        }
        input
    }

    const fn committed_error(self) -> &'static str {
        match self {
            Self::Add => "creation_committed_refresh_required",
            Self::Create => "object_committed_refresh_required",
            Self::Form => "form_committed_refresh_required",
            Self::Property | Self::RoleRights => "property_committed_refresh_required",
        }
    }

    const fn invalid_error(self) -> &'static str {
        match self {
            Self::Add => "creation_invalid",
            Self::Create => "object_invalid",
            Self::Form => "form_invalid",
            Self::Property | Self::RoleRights => "property_invalid",
        }
    }
}

// Каталог не знает версию компонента. Схему операции и свежий снимок формы
// клиент получает отдельно, а существование процедуры проверяет preview.
fn form_discovery(schema_pointer: &str) -> Value {
    json!({
        "version":1,"requireBoth":true,"previewRequired":true,"writableIsAuthorization":false,
        "onMissingOrMismatch":"stop","automaticRetry":false,
        "editRequestSchemaFrom":{
            "tool":"metadata.object_schema","copyIfPresent":["project"],"omit":["parent","kind"],
            "pointer":schema_pointer,"operationsPointer":"/$defs/formOperation/oneOf"
        },
        "stateFrom":{
            "tool":form_schema::NAME,"copyIfPresent":["project"],"field":"formId",
            "sections":[form_schema::SECTION],"omit":["typeOwnerId"],"fresh":true,"matchFormId":true,
            "require":{"/result/projection":FormSchemaSection::Nodes.projection(),
                "/result/xmlContext/targetKind":"formPayload","/result/writable":true},
            "formPointer":"/result/form","pathPointer":"/result/path","nodesPointer":"/result/nodes",
            "xmlContextPointer":"/result/xmlContext","snapshotPointer":"/result/snapshot"
        },
        "existingHandler":{
            "select":{"/properties/kind/const":"setEvent"},
            "require":{"/properties/requireExisting/type":"boolean"},
            "operationFields":{"kind":"setEvent","target":{"kind":"root"},"requireExisting":true},
            "events":["OnOpen","OnCreateAtServer"],"handlerRequired":true,"allowDowngrade":false,
            "previewChecks":{
                "operationsPointer":"/result/prepared/request/operations",
                "inputsPointer":"/result/inputs","module":"Ext/Form/Module.bsl",
                "sourceSnapshotPointer":"/result/prepared/sourceSnapshot"
            }
        }
    })
}

/// Ordered matches use exact values at JSON pointers into the full response. The fallback also
/// covers a lost response: neither an exit status nor the absence of a flag proves a rollback.
fn outcomes(family: Family, apply: bool) -> Value {
    let input_error = if family == Family::Add {
        "creation_input_invalid"
    } else {
        "object_input_invalid"
    };
    let rejected = if apply { "rejected" } else { "notWritten" };
    let fallback = if apply {
        json!({"writeOutcome":"unknown","nextAction":"inspectState"})
    } else {
        json!({"writeOutcome":"notWritten","nextAction":"stop"})
    };
    let mut errors = Vec::new();
    if apply {
        errors.push(json!({
            "when":{"/error/details/writeOutcomeUnknown":true},
            "writeOutcome":"unknown","nextAction":"inspectState"
        }));
        errors.push(json!({
            "when":{"/error/kind":family.committed_error()},
            "writeOutcome":"committed","nextAction":"refreshState"
        }));
        // Publishing Rights.xml can succeed before the project session fails to refresh.
        if family == Family::RoleRights {
            errors.push(json!({
                "when":{"/error/kind":"object_committed_refresh_required"},
                "writeOutcome":"committed","nextAction":"refreshState"
            }));
        }
        errors.push(json!({
            "when":{"/error/kind":"write_flag_required"},
            "writeOutcome":"rejected","nextAction":"obtainApproval"
        }));
        errors.push(json!({
            "when":{"/error/kind":"property_recovery_required"},
            "writeOutcome":"unknown","nextAction":"inspectRecovery"
        }));
        if family.uses_plan() {
            errors.push(json!({
                "when":{"/error/kind":input_error,"/error/details/field":"plan"},
                "writeOutcome":"rejected","nextAction":"discardPlan"
            }));
        }
    }
    for (kind, action) in [
        (family.invalid_error(), "checkInput"),
        ("property_conflict", "refreshAndReview"),
        ("property_read_only", "stop"),
        ("invalid_request", "checkInput"),
        ("invalid_arguments", "checkInput"),
        ("invalid_json", "checkInput"),
        ("input_too_large", "checkLimits"),
        ("invalid_field", "checkInput"),
        ("missing_field", "checkInput"),
        ("unknown_field", "checkInput"),
        ("component_missing", "checkComponent"),
        ("component_invalid", "checkComponent"),
        ("component_incompatible", "checkComponent"),
    ] {
        errors.push(json!({
            "when":{"/error/kind":kind},"writeOutcome":rejected,"nextAction":action
        }));
    }
    if family == Family::Add {
        for kind in [
            "creation_collision",
            "creation_invalid_name",
            "creation_unsupported_owner",
        ] {
            errors.push(json!({"when":{"/error/kind":kind},"writeOutcome":rejected,"nextAction":"checkInput"}));
        }
    }
    if family == Family::RoleRights {
        errors.push(json!({"when":{"/error/kind":"object_invalid"},
            "writeOutcome":rejected,"nextAction":"stop"}));
    } else if family == Family::Property {
        errors.push(json!({"when":{"/error/kind":"property_context_required"},
            "writeOutcome":rejected,"nextAction":"refreshAndReview"}));
    } else {
        errors.push(json!({"when":{"/error/kind":input_error},
            "writeOutcome":rejected,"nextAction":"checkInput"}));
    }
    let success = if apply {
        json!({"writeOutcome":"applied","nextAction":"refreshState"})
    } else {
        json!({"writeOutcome":"notWritten","nextAction":"reviewPreview"})
    };
    json!({"automaticRetry":false,"success":success,"errors":errors,"fallback":fallback})
}
