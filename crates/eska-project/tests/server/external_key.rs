use super::{Client, fs, json, support};

const MD: &str = "http://v8.1c.ru/8.3/MDClasses";
const ID: &str = "external-data-source:Remote/external-data-table:Orders";
const KEY_PREFIX: &str = "ExternalDataSource.Remote.Table.Orders.Field.";

#[test]
fn external_table_key_keeps_the_declared_data_mode() {
    for (mode, allowed) in [("ObjectData", false), ("NonobjectData", true)] {
        let stand = support::TestDir::new();
        let source = stand.0.join("src");
        let table = source.join("ExternalDataSources/Remote/Tables/Orders.xml");
        fs::create_dir_all(table.parent().unwrap()).unwrap();
        fs::write(
            stand.0.join("eska.toml"),
            "[project]\ntype='configuration'\n",
        )
        .unwrap();
        fs::write(source.join("Configuration.xml"),format!("<MetaDataObject xmlns='{MD}' version='2.20'><Configuration uuid='11111111-1111-4111-8111-111111111111'><Properties><Name>Demo</Name></Properties><ChildObjects><ExternalDataSource>Remote</ExternalDataSource></ChildObjects></Configuration></MetaDataObject>")).unwrap();
        fs::write(source.join("ExternalDataSources/Remote.xml"),format!("<MetaDataObject xmlns='{MD}' version='2.20'><ExternalDataSource uuid='22222222-2222-4222-8222-222222222222'><Properties><Name>Remote</Name></Properties><ChildObjects><Table>Orders</Table></ChildObjects></ExternalDataSource></MetaDataObject>")).unwrap();
        let original = format!(
            "<MetaDataObject xmlns='{MD}' xmlns:xr='http://v8.1c.ru/8.3/xcf/readable' version='2.20'><Table uuid='33333333-3333-4333-8333-333333333333'><Properties><Name>Orders</Name><TableType>Table</TableType><TableDataType>{mode}</TableDataType><KeyFields/></Properties><ChildObjects><Field uuid='44444444-4444-4444-8444-444444444444'><Properties><Name>Code</Name></Properties></Field><Field uuid='55555555-5555-4555-8555-555555555555'><Properties><Name>Region</Name></Properties></Field></ChildObjects></Table></MetaDataObject>"
        );
        fs::write(&table, &original).unwrap();
        let mut client = Client::new(&stand.0, "ru");
        client.request("initialize",&json!({"apiVersion":{"major":1,"minor":120},"client":{"name":"external-key","version":"1"},"allowPropertyEdits":true}));
        let session=client.request("workspace/open",&json!({"start":{"value":stand.0,"encoding":"utf-8"},"selection":{"kind":"current"},"diskCache":false}));
        let project = &session["projects"][0];
        let mut args = json!({"sessionId":session["sessionId"],"projectId":project["projectId"],"generation":project["generation"],"objectId":ID});
        let editing = client.request("metadata/propertyEditing", &args);
        args["snapshot"] = editing["snapshot"].clone();
        args["contextSnapshot"] = editing["contextSnapshot"].clone();
        args["path"] = json!([{"key":{"name":"KeyFields","namespace":MD},"occurrence":0}]);
        args["change"] = json!({"kind":"references","values":[format!("{KEY_PREFIX}Region"),format!("{KEY_PREFIX}Code")]});
        if allowed {
            assert_eq!(
                client.request("metadata/previewProperty", &args)["valid"],
                true
            );
            assert_eq!(fs::read_to_string(&table).unwrap(), original);
            client.request("metadata/updateProperty", &args);
            let output = fs::read_to_string(&table).unwrap();
            assert!(output.contains("<TableDataType>NonobjectData</TableDataType>"));
            assert!(output.find("Field.Region").unwrap() < output.find("Field.Code").unwrap());
            assert!(client.response("metadata/updateProperty", &args)["error"].is_object());
        } else {
            for method in ["metadata/previewProperty", "metadata/updateProperty"] {
                assert!(client.response(method, &args)["error"].is_object());
            }
            assert_eq!(fs::read_to_string(&table).unwrap(), original);
        }
        client.finish();
    }
}
