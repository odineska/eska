//! A register flag is not an arbitrary reference to another chart.
use super::input_by_string::{fixture, write};
use super::{Client, TestDir, assert_raw, context, inspect, json, property, read_sheet};

const ROOT: &str = "accounting-register:Ledger";
const DIM: &str = "accounting-register:Ledger/dimension:Currency";
const RES: &str = "accounting-register:Ledger/resource:Amount";
const FLAG: &str = "chart-of-accounts:Ledger/accounting-flag:Currency";
const EXT: &str = "chart-of-accounts:Ledger/ext-dimension-accounting-flag:Currency";
const REGISTER: &str = "src/AccountingRegisters/Ledger.xml";
const CHART: &str = "src/ChartsOfAccounts/Ledger.xml";
const SELECTED: &str = "<ChartOfAccounts>ChartOfAccounts.Ledger</ChartOfAccounts>";
const ACCOUNT: &str =
    "<AccountingFlag>ChartOfAccounts.Ledger.AccountingFlag.Currency</AccountingFlag>";
const ANALYTICS: &str = "<ExtDimensionAccountingFlag>ChartOfAccounts.Ledger.ExtDimensionAccountingFlag.Currency</ExtDimensionAccountingFlag>";
const CAPTIONS: &str = "<Synonym><v:item><v:lang>ru</v:lang><v:content>Валюта</v:content></v:item><v:item><v:lang>en</v:lang><v:content>Currency</v:content></v:item></Synonym>";
fn child(kind: &str, name: &str, props: &str) -> String {
    format!(
        "<{kind} uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>{name}</Name>{CAPTIONS}{props}</Properties></{kind}>"
    )
}
fn sample(selected: &str, dimension: &str, resource: &str) -> TestDir {
    let dir = fixture(
        "",
        "",
        "<AccountingRegister>Ledger</AccountingRegister><ChartOfAccounts>Ledger</ChartOfAccounts><ChartOfAccounts>Other</ChartOfAccounts>",
    );
    write(
        &dir,
        REGISTER,
        "AccountingRegister",
        "Ledger",
        selected,
        &format!(
            "{}{}",
            child("Dimension", "Currency", dimension),
            child("Resource", "Amount", resource)
        ),
    );
    for name in ["Ledger", "Other"] {
        write(
            &dir,
            &format!("src/ChartsOfAccounts/{name}.xml"),
            "ChartOfAccounts",
            name,
            "",
            &format!(
                "{}{}",
                child("AccountingFlag", "Currency", ""),
                child("ExtDimensionAccountingFlag", "Currency", "")
            ),
        );
    }
    dir
}

#[test]
fn accounting_flags_match_cli_tools_rpc_and_reveal() {
    let dir = sample(SELECTED, ACCOUNT, &format!("{ACCOUNT}{ANALYTICS}"));
    let before = super::super::bytes(&dir.0);
    for lang in ["ru-RU", "en-US"] {
        let mut client = Client::new(lang);
        client.ok("initialize",json!({"apiVersion":{"major":1,"minor":138},"client":{"name":"accounting-flags","version":"1"},"locale":lang,"allowPropertyEdits":true}));
        let open = client.open(&dir.0);
        for (id, rows) in [
            (DIM, vec![("AccountingFlag", FLAG)]),
            (
                RES,
                vec![
                    ("AccountingFlag", FLAG),
                    ("ExtDimensionAccountingFlag", EXT),
                ],
            ),
        ] {
            let cli = inspect(&dir, id, lang, false);
            assert_eq!(inspect(&dir, id, lang, true), cli);
            let request = || context(&open, json!({"objectId":id}));
            let rpc = client.ok("metadata/properties", request());
            for (name, target) in rows {
                let field = property(&rpc, name);
                assert_eq!(field, property(&cli, name));
                assert_eq!(field["presentation"]["target"], target);
                assert_eq!(
                    field["presentation"]["caption"],
                    json!({"ru-RU":"Валюта","en-US":"Currency"})
                );
                let reveal = client.ok(
                    "metadata/reveal",
                    context(&open, json!({"objectId":target})),
                );
                assert_eq!(
                    reveal["ancestry"].as_array().unwrap().last().unwrap()["objectId"],
                    target
                );
            }
            let mut expected = context(&open, cli["editing"].clone());
            expected["eventSequence"] = json!("0");
            assert_eq!(client.ok("metadata/propertyEditing", request()), expected);
        }
        client.finish();
        assert_eq!(super::super::bytes(&dir.0), before);
    }
}

#[test]
fn accounting_flags_reject_wrong_chart_kind_and_ambiguous_source() {
    for (selected, value) in [
        (
            SELECTED.to_owned(),
            ACCOUNT.replace("Ledger.AccountingFlag", "Other.AccountingFlag"),
        ),
        (
            SELECTED.to_owned(),
            ACCOUNT.replace("Ledger.AccountingFlag", "Ledger.ExtDimensionAccountingFlag"),
        ),
        (SELECTED.replace("Ledger", "Other"), ACCOUNT.to_owned()),
        (SELECTED.repeat(2), ACCOUNT.to_owned()),
        (
            SELECTED.replace("<ChartOfAccounts>", "<ChartOfAccounts extra='1'>"),
            ACCOUNT.to_owned(),
        ),
        (SELECTED.to_owned(), ACCOUNT.repeat(2)),
        (
            SELECTED.to_owned(),
            ACCOUNT.replace("<AccountingFlag>", "<AccountingFlag extra='1'>"),
        ),
    ] {
        let dir = sample(&selected, &value, &format!("{value}{ANALYTICS}"));
        for id in [DIM, RES] {
            let rpc = read_sheet(&dir, id);
            for field in rpc["properties"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|p| p["key"]["name"] == "AccountingFlag")
            {
                assert_raw(field);
            }
            assert_eq!(
                rpc["properties"],
                inspect(&dir, id, "en-US", true)["properties"]
            );
        }
    }
    let dir = sample(SELECTED, ANALYTICS, "<AccountingFlag/>");
    assert_raw(property(
        &read_sheet(&dir, DIM),
        "ExtDimensionAccountingFlag",
    ));
    assert_eq!(
        property(&read_sheet(&dir, RES), "AccountingFlag")["presentation"]["kind"],
        "empty"
    );
}

#[test]
fn accounting_flags_require_live_canonical_source_and_target() {
    let dir = sample(SELECTED, ACCOUNT, ANALYTICS);
    let mut client = Client::new("en-US");
    client.initialize("en-US");
    let open = client.open(&dir.0);
    let request = || context(&open, json!({"objectId":DIM}));
    assert_eq!(
        property(
            &client.ok("metadata/properties", request()),
            "AccountingFlag"
        )["presentation"]["target"],
        FLAG
    );
    write(
        &dir,
        REGISTER,
        "AccountingRegister",
        "Ledger",
        &SELECTED.replace("Ledger", "Other"),
        &child("Dimension", "Currency", ACCOUNT),
    );
    let changed = client.request("metadata/properties", request());
    assert_eq!(changed["error"]["data"]["kind"], "source_changed");
    client.finish();
    assert_raw(property(&read_sheet(&dir, DIM), "AccountingFlag"));
    let dir = sample(SELECTED, ACCOUNT, ANALYTICS);
    write(
        &dir,
        CHART,
        "ChartOfAccounts",
        "Ledger",
        "",
        &format!(
            "{}{}",
            child("AccountingFlag", "Currency", ""),
            child("AccountingFlag", "currency", "")
        ),
    );
    assert!(
        property(&read_sheet(&dir, DIM), "AccountingFlag")["presentation"]
            .get("target")
            .is_none()
    );
    let dir = sample(SELECTED, ACCOUNT, ANALYTICS);
    write(
        &dir,
        "src/Configuration.xml",
        "Configuration",
        "Sample",
        "",
        "<AccountingRegister>Ledger</AccountingRegister><ChartOfAccounts>Other</ChartOfAccounts>",
    );
    assert!(
        property(&read_sheet(&dir, DIM), "AccountingFlag")["presentation"]
            .get("target")
            .is_none()
    );
    assert!(
        property(&read_sheet(&dir, ROOT), "ChartOfAccounts")["presentation"]
            .get("target")
            .is_none()
    );
}
