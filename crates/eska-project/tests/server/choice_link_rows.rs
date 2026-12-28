use super::{Client, fs, json, support};

const MD: &str = "http://v8.1c.ru/8.3/MDClasses";
const FIXED: &str = "<ChoiceParameters><app:item name='Отбор.Group'><app:value i:type='x:string'>A</app:value></app:item></ChoiceParameters>";

#[path = "../../../../tests/fixtures/choice-link-creation.rs"]
mod creation;

#[test]
fn created_document_catalog_reference_accepts_its_first_choice_link() {
    let stand = creation::fixture();
    let path = stand.0.join("src/Documents/Sale.xml");
    let before = fs::read_to_string(&path).unwrap();
    let catalog = stand.0.join("src/Catalogs/Goods.xml");
    let goods = fs::read(&catalog).unwrap();
    let mut client = Client::new(&stand.0, "ru");
    client.request("initialize", &json!({"apiVersion":{"major":1,"minor":128},"client":{"name":"created-choice-link","version":"1"},"allowPropertyEdits":true}));
    let session = client.request("workspace/open", &json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
    let project = &session["projects"][0];
    let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"owner":"document:Sale"});
    let schema = client.request("metadata/creationSchema", &args);
    args.as_object_mut().unwrap().remove("owner");
    args["request"] = json!({"owner":"document:Sale","snapshot":schema["snapshot"],"kind":"attribute","name":"Target","types":[{"kind":"reference","object":"catalog:Goods"}]});
    let plan = client.request("metadata/previewCreate", &args);
    assert_eq!(fs::read_to_string(&path).unwrap(), before);
    args.as_object_mut().unwrap().remove("request");
    args["prepared"] = plan["prepared"].clone();
    let created = client.request("metadata/create", &args);
    assert_eq!(created["objectId"], "document:Sale/attribute:Target");
    let baseline = fs::read_to_string(&path).unwrap();
    assert!(baseline.contains("<ChoiceParameterLinks/>"));
    let mut edit = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":created["generation"],"objectId":created["objectId"]});
    let editing = client.request("metadata/propertyEditing", &edit);
    let list = json!([{"key":{"name":"ChoiceParameterLinks","namespace":MD},"occurrence":0}]);
    assert_eq!(editing["choiceLinkList"], list);
    edit["snapshot"] = editing["snapshot"].clone();
    edit["path"] = list;
    edit["change"] = json!({"kind":"addChoiceLink","name":"Отбор.Group","source":"Document.Sale.Attribute.Source"});
    let choices = client.request("metadata/propertyReferenceChoices", &edit);
    assert!(
        choices["choices"]
            .as_array()
            .unwrap()
            .iter()
            .any(|choice| choice["value"] == "Document.Sale.Attribute.Source")
    );
    let preview = client.request("metadata/previewProperty", &edit);
    assert_eq!(preview["valid"], true);
    assert_eq!(fs::read_to_string(&path).unwrap(), baseline);
    let updated = client.request("metadata/updateProperty", &edit);
    let expected = baseline.replace(
        "<ChoiceParameterLinks/>",
        concat!(
            "<ChoiceParameterLinks><xr:Link><xr:Name>Отбор.Group</xr:Name>",
            "<xr:DataPath xsi:type=\"xs:string\">Document.Sale.Attribute.Source</xr:DataPath>",
            "<xr:ValueChange>DontChange</xr:ValueChange></xr:Link></ChoiceParameterLinks>"
        ),
    );
    assert_eq!(fs::read_to_string(&path).unwrap(), expected);
    let undo = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":updated["generation"],"objectId":created["objectId"],"snapshot":updated["editing"]["snapshot"],"direction":"undo"});
    client.request("metadata/undoProperty", &undo);
    assert_eq!(fs::read_to_string(&path).unwrap(), baseline);
    assert_eq!(fs::read(&catalog).unwrap(), goods);
    client.finish();
}

#[test]
fn choice_link_rows_are_typed_and_preserve_the_fixed_parameter() {
    check_choice_link_rows("document", "Document", "Documents", false);
}

#[test]
fn catalog_choice_link_rows_share_the_document_contract() {
    check_choice_link_rows("catalog", "Catalog", "Catalogs", false);
}

#[test]
fn document_tabular_choice_link_source_is_limited_to_its_own_row() {
    check_choice_link_rows("document", "Document", "Documents", true);
}

#[test]
fn catalog_tabular_choice_link_source_is_limited_to_its_own_row() {
    check_choice_link_rows("catalog", "Catalog", "Catalogs", true);
}

fn check_choice_link_rows(kind: &str, tag: &str, directory: &str, tabular: bool) {
    let owner_id = if tabular {
        format!("{kind}:Order/tabular-section:Rows")
    } else {
        format!("{kind}:Order")
    };
    let id = format!("{owner_id}/attribute:Target");
    let source = if tabular {
        format!("{tag}.Order.TabularSection.Rows.Attribute.Source")
    } else {
        format!("{tag}.Order.Attribute.Source")
    };
    let stand = support::TestDir::new();
    let src = stand.0.join("src");
    let doc = src.join(directory).join("Order.xml");
    fs::create_dir_all(doc.parent().unwrap()).unwrap();
    fs::write(
        stand.0.join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    fs::write(src.join("Configuration.xml"),format!("<MetaDataObject xmlns='{MD}' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Demo</Name></Properties><ChildObjects><{tag}>Order</{tag}></ChildObjects></Configuration></MetaDataObject>")).unwrap();
    let attributes = format!(
        "<Attribute uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Target</Name><ChoiceParameterLinks/>{FIXED}</Properties></Attribute><Attribute uuid='44444444-4444-4444-8444-444444444444'><Properties><Name>Source</Name></Properties></Attribute>"
    );
    let fields = if tabular {
        format!(
            "<Attribute uuid='55555555-5555-4555-8555-555555555555'><Properties><Name>Source</Name></Properties></Attribute><TabularSection uuid='66666666-6666-4666-8666-666666666666'><Properties><Name>Rows</Name></Properties><ChildObjects>{attributes}</ChildObjects></TabularSection><TabularSection uuid='77777777-7777-4777-8777-777777777777'><Properties><Name>Other</Name></Properties><ChildObjects><Attribute uuid='88888888-8888-4888-8888-888888888888'><Properties><Name>Source</Name></Properties></Attribute></ChildObjects></TabularSection>"
        )
    } else {
        attributes
    };
    let original = format!(
        "\u{feff}<?xml version='1.0'?>\r\n<MetaDataObject xmlns='{MD}' xmlns:r='http://v8.1c.ru/8.3/xcf/readable' xmlns:app='http://v8.1c.ru/8.2/managed-application/core' xmlns:i='http://www.w3.org/2001/XMLSchema-instance' xmlns:x='http://www.w3.org/2001/XMLSchema' version='2.20'><{tag} uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Order</Name></Properties><ChildObjects>{fields}</ChildObjects></{tag}></MetaDataObject>\r\n"
    );
    fs::write(&doc, &original).unwrap();
    for minor in [127, 128] {
        let mut client = Client::new(&stand.0, "ru");
        let init = client.request("initialize",&json!({"apiVersion":{"major":1,"minor":minor},"client":{"name":"choice-link-rows","version":"1"},"allowPropertyEdits":true}));
        assert_eq!(
            init["capabilities"]["choiceLinkRows"].as_bool(),
            (minor == 128).then_some(true)
        );
        let session = client.request("workspace/open",&json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &session["projects"][0];
        let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":id});
        let editing = client.request("metadata/propertyEditing", &args);
        args["snapshot"] = editing["snapshot"].clone();
        args["path"] =
            json!([{"key":{"name":"ChoiceParameterLinks","namespace":MD},"occurrence":0}]);
        args["change"] = json!({"kind":"addChoiceLink","name":"Отбор.Group","source":source});
        if minor == 127 {
            assert!(editing.get("choiceLinkList").is_none());
            for method in [
                "metadata/propertyReferenceChoices",
                "metadata/previewProperty",
                "metadata/updateProperty",
            ] {
                assert_eq!(client.response(method, &args)["error"]["code"], -32602);
            }
            assert_eq!(fs::read_to_string(&doc).unwrap(), original);
            client.finish();
            continue;
        }
        assert_eq!(editing["choiceLinkList"], args["path"]);
        let choices = client.request("metadata/propertyReferenceChoices", &args);
        assert_eq!(choices["choices"].as_array().unwrap().len(), 1);
        assert_eq!(choices["choices"][0]["value"], source);
        let mut invalid = args.clone();
        invalid["change"]["source"] = json!(format!("{tag}.Foreign.Attribute.Source"));
        assert!(client.response("metadata/updateProperty", &invalid)["error"].is_object());
        if tabular {
            reject_out_of_scope_sources(&mut client, &mut invalid, tag);
        }
        let preview = client.request("metadata/previewProperty", &args);
        assert_eq!(preview["valid"], true);
        assert_eq!(fs::read_to_string(&doc).unwrap(), original);
        let added = client.request("metadata/updateProperty", &args);
        let expected = original.replace("<ChoiceParameterLinks/>", &format!("<ChoiceParameterLinks><r:Link><r:Name>Отбор.Group</r:Name><r:DataPath i:type=\"x:string\">{source}</r:DataPath><r:ValueChange>DontChange</r:ValueChange></r:Link></ChoiceParameterLinks>"));
        assert_eq!(fs::read_to_string(&doc).unwrap(), expected);
        args["generation"] = added["generation"].clone();
        args["change"] = json!({"kind":"removeChoiceLink","name":"Отбор.Group"});
        assert!(client.response("metadata/updateProperty", &args)["error"].is_object());
        assert_eq!(fs::read_to_string(&doc).unwrap(), expected);
        args["snapshot"] = added["editing"]["snapshot"].clone();
        let mut duplicate = args.clone();
        duplicate["change"] = json!({"kind":"addChoiceLink","name":"отбор.group","source":source});
        assert!(client.response("metadata/updateProperty", &duplicate)["error"].is_object());
        let removed = client.request("metadata/updateProperty", &args);
        assert_eq!(fs::read_to_string(&doc).unwrap(), original);
        let undo = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":removed["generation"],"objectId":id,"snapshot":removed["editing"]["snapshot"],"direction":"undo"});
        client.request("metadata/undoProperty", &undo);
        assert_eq!(fs::read_to_string(&doc).unwrap(), expected);
        client.finish();
    }
}

fn reject_out_of_scope_sources(client: &mut Client, invalid: &mut serde_json::Value, tag: &str) {
    for wrong in [
        "Order.Attribute.Source",
        "Order.TabularSection.Other.Attribute.Source",
        "Order.TabularSection.Rows.Attribute.Target",
        "Order.TabularSection.Rows.StandardAttribute.LineNumber",
    ] {
        invalid["change"]["source"] = json!(format!("{tag}.{wrong}"));
        assert!(
            client.response("metadata/updateProperty", invalid)["error"].is_object(),
            "{wrong}"
        );
    }
}
