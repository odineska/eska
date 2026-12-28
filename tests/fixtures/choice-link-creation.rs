//! Compact XML 2.20 descriptors without the namespace bindings needed by the first link.
use crate::support::TestDir;
use std::fs;

pub fn fixture() -> TestDir {
    let stand = TestDir::new();
    let src = stand.0.join("src");
    fs::write(
        stand.0.join("eska.toml"),
        "[project]\ntype='configuration'\n",
    )
    .unwrap();
    for (file, tag, name, id, attribute) in [
        ("Configuration.xml", "Configuration", "Demo", 1, None),
        ("Documents/Sale.xml", "Document", "Sale", 2, Some("Source")),
        ("Catalogs/Goods.xml", "Catalog", "Goods", 3, Some("Group")),
    ] {
        let children = attribute.map_or_else(
            || "<Document>Sale</Document><Catalog>Goods</Catalog>".to_owned(),
            |field| format!("<Attribute uuid='44444444-4444-4444-8444-44444444444{id}'><Properties><Name>{field}</Name><Type><v8:Type>cfg:CatalogRef.Goods</v8:Type></Type></Properties></Attribute>"),
        );
        let path = src.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!(
            "<MetaDataObject xmlns='http://v8.1c.ru/8.3/MDClasses' version='2.20' \
             xmlns:v8='http://v8.1c.ru/8.1/data/core' xmlns:cfg='http://v8.1c.ru/8.1/data/enterprise/current-config'>\
             <{tag} uuid='11111111-1111-4111-8111-11111111111{id}'><Properties><Name>{name}</Name></Properties>\
             <ChildObjects>{children}</ChildObjects></{tag}></MetaDataObject>"
        )).unwrap();
    }
    stand
}
