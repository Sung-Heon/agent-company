use super::*;

#[test]
fn a_worker_key_is_read_only_from_one_plain_line() {
    let document = b"export BARE=sk-1 \nSINGLE='a b'\nDOUBLE=\"c d\" # note\nCOMMENTED=v#x # c\nHALF=sk-\"x\"\nREFERENCE=$OTHER\nTICK=`x`\nESCAPED=\"a\\\"b\"\nMULTI='first\nINSIDE=never'\nEMPTY=\n";
    let read = settings(document).unwrap();
    let one_line = |name: &str| read[name].one_line;
    assert_eq!(one_line("BARE"), Some("sk-1"));
    assert_eq!(one_line("SINGLE"), Some("a b"));
    assert_eq!(one_line("DOUBLE"), Some("c d"));
    assert_eq!(one_line("COMMENTED"), Some("v#x"));
    for unread in ["HALF", "REFERENCE", "TICK", "ESCAPED", "MULTI"] {
        assert!(read[unread].ready, "{unread} is set");
        assert_eq!(one_line(unread), None, "{unread}");
    }
    assert!(!read["EMPTY"].ready && one_line("EMPTY").is_none());
    assert!(!read.contains_key("INSIDE"));
    assert!(names(document, false).unwrap()["MULTI"]);
}

#[test]
fn secret_values_include_multiline_quoted_and_escaped_forms() {
    let document = b"TOKEN='first\nsecond'\nDOUBLE=\"a\\\"b\"\nTICK=`c d`\nPLAIN=bare # note\n";
    for (name, value) in [
        ("TOKEN", Some("first\nsecond")),
        ("DOUBLE", Some("a\"b")),
        ("TICK", Some("c d")),
        ("PLAIN", Some("bare")),
        ("MISSING", None),
    ] {
        assert_eq!(decode(document, name).unwrap().as_deref(), value);
    }
}
