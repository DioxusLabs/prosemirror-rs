//! Unchanged nodes are shared between document versions.

use prosemirror::dynamic::types::Dyn;
use prosemirror::dynamic::DynamicSchema;
use prosemirror::model::{Fragment, Node};
use prosemirror::transform::Transform;
use serde_json::json;

#[test]
fn edits_share_unchanged_nodes() {
    let schema = DynamicSchema::from_json(&json!({
        "nodes": {
            "doc": {"content": "block+"},
            "paragraph": {"content": "text*", "group": "block"},
            "blockquote": {"content": "block+", "group": "block"},
            "text": {},
        },
    }))
    .unwrap();
    schema.with_types(|| {
        let paragraph = json!({"type": "paragraph", "content": [{"type": "text", "text": "ab"}]});
        let doc = schema
            .node_from_json(&json!({"type": "doc", "content": [
                paragraph,
                {"type": "blockquote", "content": [paragraph, paragraph]},
                paragraph,
            ]}))
            .unwrap();

        let mut tr = Transform::<Dyn>::new(doc.clone());
        assert!(tr.doc.ptr_eq(&doc));
        // Inside the first paragraph of the blockquote.
        tr.insert(7, Fragment::from(vec![schema.text("x")]));
        assert_eq!(tr.doc.text_content(), "abaxbabab");
        assert_eq!(doc.text_content(), "abababab");

        let child = |node: &prosemirror::dynamic::DynamicNode, i| node.child(i).unwrap().clone();
        assert!(child(&tr.doc, 0).ptr_eq(&child(&doc, 0)));
        assert!(child(&tr.doc, 2).ptr_eq(&child(&doc, 2)));
        let (new_quote, old_quote) = (child(&tr.doc, 1), child(&doc, 1));
        assert!(!new_quote.ptr_eq(&old_quote));
        assert!(!child(&new_quote, 0).ptr_eq(&child(&old_quote, 0)));
        assert!(child(&new_quote, 1).ptr_eq(&child(&old_quote, 1)));
    });
}
