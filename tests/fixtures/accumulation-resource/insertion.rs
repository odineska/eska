pub fn assert_insertion(before: &str, after: &str, uuid: &str) {
    let start = after.find(&format!("<Resource uuid=\"{uuid}\"")).unwrap();
    let end = start + after[start..].find("</Resource>").unwrap() + "</Resource>".len();
    let inserted = &after[start..end];
    for marker in [
        "<Name>NewAmount</Name>",
        "<v8:Type>xs:decimal</v8:Type>",
        "<v8:Digits>15</v8:Digits>",
        "<v8:FractionDigits>2</v8:FractionDigits>",
        "<v8:AllowedSign>Any</v8:AllowedSign>",
        "<FillChecking>DontCheck</FillChecking>",
        "<FullTextSearch>Use</FullTextSearch>",
    ] {
        assert!(inserted.contains(marker), "{marker}: {inserted}");
    }
    assert!(!inserted.contains("Indexing"));
    assert!(after.find("<Name>ProbeValue</Name>").unwrap() < start);
    assert!(end < after.find("<Name>ProbeKey</Name>").unwrap());
    assert_eq!(format!("{}{}", &after[..start], &after[end..]), before);
}
