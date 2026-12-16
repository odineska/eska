use super::*;

#[test]
fn existing_own_style_color_has_a_reviewed_rpc_edit() {
    fn copy_tree(input: &Path, output: &Path) {
        fs::create_dir_all(output).unwrap();
        for entry in fs::read_dir(input).unwrap().map(Result::unwrap) {
            let from = entry.path();
            let to = output.join(entry.file_name());
            if from.is_dir() {
                copy_tree(&from, &to);
            } else {
                fs::copy(from, to).unwrap();
            }
        }
    }

    let stand = support::TestDir::new();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/forms/native-style-composition/first");
    copy_tree(&fixture, &stand.0.join("src"));
    fs::write(stand.0.join("eska.toml"), "[project]\ntype='extension'\n").unwrap();
    let body = stand.0.join("src/Styles/F_ReportStyle/Ext/Style.xml");
    let item = stand.0.join("src/StyleItems/F_ProbeColor.xml");
    let original = fs::read_to_string(&body).unwrap();
    let item_source = fs::read_to_string(&item).unwrap();
    for (minor, writable) in [
        (114, true),
        (115, false),
        (115, true),
        (116, false),
        (116, true),
    ] {
        fs::write(&body, &original).unwrap();
        let mut client = Client::new(&stand.0, "ru");
        let hello = client.request("initialize", &json!({
            "apiVersion":{"major":1,"minor":minor},"client":{"name":"style","version":"1"},"allowPropertyEdits":writable
        }));
        assert_eq!(
            hello["capabilities"]["styleColorOverride"] == true,
            minor >= 115 && writable
        );
        assert_eq!(
            hello["capabilities"]["styleColorOverrides"] == true,
            minor >= 116
        );
        let session = client.request("workspace/open", &json!({
            "start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false
        }));
        let project = &session["projects"][0];
        let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],
            "styleId":"style:F_ReportStyle","itemId":"style-item:F_ProbeColor"});
        check_style_rows(&mut client, &args, &body, &original, minor, writable);
        if minor == 114 {
            let result = client.response("metadata/styleColorOverride", &args);
            assert_eq!(result["error"]["code"], -32601);
            client.finish();
            continue;
        }
        let read = client.request("metadata/styleColorOverride", &args);
        assert_eq!(read["writable"], writable);
        assert_eq!(read["value"], "#FF00FF");
        assert_eq!(read["paths"].as_array().unwrap().len(), 4);
        args["snapshot"] = read["snapshot"].clone();
        args["value"] = "#CC22EE".into();
        if !writable {
            assert_eq!(
                client.response("metadata/styleColorOverridePreview", &args)["error"]["data"]["kind"],
                "property_read_only"
            );
            client.finish();
            continue;
        }
        let preview = client.request("metadata/styleColorOverridePreview", &args);
        assert_eq!(preview["before"], "#FF00FF");
        assert_eq!(preview["after"], "#CC22EE");
        assert_eq!(fs::read_to_string(&body).unwrap(), original);
        args["outputSnapshot"] = preview["outputSnapshot"].clone();
        fs::write(&item, format!("{item_source}<!-- stale snapshot -->")).unwrap();
        assert!(client.response("metadata/styleColorOverrideApply", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&body).unwrap(), original);
        fs::write(&item, &item_source).unwrap();
        let applied = client.request("metadata/styleColorOverrideApply", &args);
        assert_eq!(applied["changed"], true);
        assert_eq!(
            fs::read_to_string(&body).unwrap(),
            original.replace("#FF00FF", "#CC22EE")
        );
        client.finish();
    }
}

fn check_style_rows(
    client: &mut Client,
    args: &Value,
    body: &Path,
    original: &str,
    minor: u32,
    writable: bool,
) {
    let mut listing_args = args.clone();
    listing_args.as_object_mut().unwrap().remove("itemId");
    let listing = client.response("metadata/styleColorOverrides", &listing_args);
    if minor < 116 {
        assert_eq!(listing["error"]["code"], -32601);
    } else {
        assert_eq!(
            listing["result"]["items"],
            json!([
                {"name":"ActivityColor","kind":"color","itemId":null,"value":"#228800","writable":false},
                {"name":"StyleItem.ProbeColor","kind":"color","itemId":null,"value":"#00FF00","writable":false},
                {"name":"StyleItem.ProbeFont","kind":"color","itemId":null,"value":"#000000","writable":false},
                {"name":"StyleItem.F_ProbeColor","kind":"color","itemId":"style-item:F_ProbeColor","value":"#FF00FF","writable":writable},
                {"name":"StyleItem.F_ProbeFont","kind":"font","itemId":null,"value":null,"writable":false}
            ])
        );
        assert_eq!(listing["result"]["generation"], args["generation"]);
        fs::write(
            body,
            original.replace(
                "</Style>",
                "<Item name=\"StyleItem.F_ProbeColor\"><Color>#0A2B3C</Color></Item></Style>",
            ),
        )
        .unwrap();
        let duplicate = client.request("metadata/styleColorOverrides", &listing_args);
        let rows = duplicate["items"].as_array().unwrap();
        assert_eq!(rows.len(), 5);
        assert!(
            rows.iter()
                .any(|row| row["name"] == "ActivityColor" && row["value"] == "#228800")
        );
        assert_eq!(
            rows[3],
            json!({
                "name":"StyleItem.F_ProbeColor","kind":"other","itemId":null,"value":null,"writable":false
            })
        );
        fs::write(body, original).unwrap();
        listing_args["styleId"] = "style:ProbeStyleValues".into();
        let borrowed = client.request("metadata/styleColorOverrides", &listing_args);
        assert_eq!(borrowed["items"], json!([]));
    }
}
