//! Static discovery for existing metadata calls. Listing cannot negotiate with the component.

mod schema;
pub(super) use schema::error as error_schema;

use eska_presentation::arguments::project::metadata::{
    AUTHORING_PLAN_LIMIT_BYTES, REQUEST_LIMIT_BYTES,
};
use serde_json::{Value, json};

use super::{LIMIT, POLICY};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Family {
    Add,
    Create,
    Form,
    Property,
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

pub(super) fn describe(name: &str, descriptor: &mut Value) {
    let Some(pair) = [CREATE, FORM, PROPERTY, ADD]
        .into_iter()
        .find(|pair| name == pair.preview || name == pair.apply)
    else {
        return;
    };
    let apply = name == pair.apply;
    let plan = apply && pair.family != Family::Property;
    if name == CREATE.preview {
        for operation in CREATE_OPERATIONS {
            descriptor["inputSchemaFromByOperation"][operation] = json!(format!(
                "metadata.object_schema:result.requestSchemas.{operation}"
            ));
        }
    }
    descriptor["workflow"] = json!({
        "version":1, "backendNegotiated":false,
        "previewTool":pair.preview, "applyTool":pair.apply, "sameProject":true,
        "previewInput":pair.family.preview_input(),
        "applyInput":pair.family.apply_input(),
        "applyGuard":{"flag":"--allow-write","approval":"callerRequired"}
    });
    descriptor["limits"] = json!({
        "stdinBytes":LIMIT,
        "backendInputField":if plan {"plan"} else {"request"},
        "backendInputBytes":if plan && pair.family != Family::Add {AUTHORING_PLAN_LIMIT_BYTES} else {REQUEST_LIMIT_BYTES},
        "backendOutputBytesPerStream":POLICY.output_limit,
        "backendTimeoutSeconds":POLICY.timeout.as_secs(),
        "backendCancellationGraceSeconds":POLICY.cancellation_grace.as_secs()
    });
    descriptor["outputSchema"] = schema::success(pair.family, apply);
    descriptor["errorSchema"] = schema::error();
    descriptor["outcomes"] = outcomes(pair.family, apply);
}

impl Family {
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
                "metadata.form_schema",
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
        };
        let mut input = json!({"field":"request","schemaFrom":{"tool":tool,"pointer":pointer},"snapshots":snapshots});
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
        if self == Self::Property {
            return json!({"field":"request","source":"originalPreviewInput","pointer":"/request"});
        }
        json!({"field":"plan","source":"fullPreviewResponse","pointer":""})
    }

    const fn committed_error(self) -> &'static str {
        match self {
            Self::Add => "creation_committed_refresh_required",
            Self::Create => "object_committed_refresh_required",
            Self::Form => "form_committed_refresh_required",
            Self::Property => "property_committed_refresh_required",
        }
    }

    const fn invalid_error(self) -> &'static str {
        match self {
            Self::Add => "creation_invalid",
            Self::Create => "object_invalid",
            Self::Form => "form_invalid",
            Self::Property => "property_invalid",
        }
    }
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
        errors.push(json!({
            "when":{"/error/kind":"write_flag_required"},
            "writeOutcome":"rejected","nextAction":"obtainApproval"
        }));
        errors.push(json!({
            "when":{"/error/kind":"property_recovery_required"},
            "writeOutcome":"unknown","nextAction":"inspectRecovery"
        }));
        if family != Family::Property {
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
    if family == Family::Property {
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
