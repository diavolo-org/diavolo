use face_tag::{FaceCategory, FaceTag};

#[test]
fn values_are_written_as_their_names() {
    for &tag in FaceTag::ALL {
        let json = serde_json::to_string(&tag).unwrap();
        assert_eq!(json, format!("\"{tag}\""));
        assert_eq!(serde_json::from_str::<FaceTag>(&json).unwrap(), tag);
    }
    for &category in FaceCategory::ALL {
        let json = serde_json::to_string(&category).unwrap();
        assert_eq!(json, format!("\"{category}\""));
        assert_eq!(
            serde_json::from_str::<FaceCategory>(&json).unwrap(),
            category
        );
    }
}

#[test]
fn anything_else_is_refused() {
    let error = serde_json::from_str::<FaceTag>("\"hapy\"").unwrap_err();
    assert!(
        error.to_string().starts_with("unknown face tag \"hapy\""),
        "{error}"
    );
    let error = serde_json::from_str::<FaceTag>("1").unwrap_err();
    assert!(
        error
            .to_string()
            .contains("expected the name of a face tag"),
        "{error}"
    );
}
