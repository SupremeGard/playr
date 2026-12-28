use serde_json::{Map, Value};

use super::super::super::MediaKind;
use super::model::{
    Collection, CollectionMember, MAX_COLLECTIONS, MAX_MEMBER_ID_CHARS, MAX_MEMBERS_PER_COLLECTION,
    loaded_name,
};

pub(super) fn decode_loaded(value: &Value) -> Option<Vec<Collection>> {
    let rows = value.as_array()?;
    Some(sanitize_loaded(rows.iter().filter_map(from_json).collect()))
}

pub(super) fn sanitize_loaded(collections: Vec<Collection>) -> Vec<Collection> {
    let mut out: Vec<Collection> = Vec::new();
    for collection in collections {
        let id = collection.id.trim().to_string();
        let name = loaded_name(&collection.name);
        if id.is_empty() || name.is_empty() || out.iter().any(|kept| kept.id == id) {
            continue;
        }
        let mut members: Vec<CollectionMember> = Vec::new();
        for member in collection.members {
            let member_id = member.id.trim().to_string();
            if member_id.is_empty()
                || member_id.chars().count() > MAX_MEMBER_ID_CHARS
                || members.iter().any(|kept| kept.id == member_id)
            {
                continue;
            }
            let title = member.title.trim().to_string();
            members.push(CollectionMember {
                title: if title.is_empty() {
                    member_id.clone()
                } else {
                    title
                },
                id: member_id,
                kind_label: member.kind_label,
                kind: member.kind,
                year: member.year,
                play_target: member
                    .play_target
                    .filter(|target| !target.trim().is_empty()),
            });
            if members.len() >= MAX_MEMBERS_PER_COLLECTION {
                break;
            }
        }
        out.push(Collection {
            id,
            name,
            members,
            created_at: collection.created_at,
        });
        if out.len() >= MAX_COLLECTIONS {
            break;
        }
    }
    out
}

pub(super) fn member_from_json(value: &Value) -> Option<CollectionMember> {
    let object = value.as_object()?;
    let string = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(ToString::to_string)
    };
    let kind_label = string("kind_label").unwrap_or_default();
    Some(CollectionMember {
        id: string("id")?,
        title: string("title").unwrap_or_default(),
        kind: MediaKind::from_legacy_label(&kind_label).unwrap_or(MediaKind::Generic),
        kind_label,
        year: object.get("year").and_then(Value::as_i64),
        play_target: string("play_target").filter(|target| !target.trim().is_empty()),
    })
}

pub(super) fn from_json(value: &Value) -> Option<Collection> {
    let object = value.as_object()?;
    let string = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(ToString::to_string)
    };
    let members = object.get("members").and_then(Value::as_array).map_or_else(
        || {
            object
                .get("member_ids")
                .and_then(Value::as_array)
                .map_or_else(Vec::new, |rows| {
                    rows.iter()
                        .filter_map(Value::as_str)
                        .map(|id| CollectionMember {
                            id: id.to_string(),
                            title: id.to_string(),
                            kind_label: String::new(),
                            kind: MediaKind::Generic,
                            year: None,
                            play_target: None,
                        })
                        .collect()
                })
        },
        |rows| rows.iter().filter_map(member_from_json).collect(),
    );
    Some(Collection {
        id: string("id")?,
        name: string("name")?,
        members,
        created_at: object.get("created_at").and_then(Value::as_u64),
    })
}

pub(super) fn member_to_json(member: &CollectionMember) -> Value {
    let mut object = Map::new();
    object.insert("id".to_string(), Value::String(member.id.clone()));
    object.insert("title".to_string(), Value::String(member.title.clone()));
    object.insert(
        "kind_label".to_string(),
        Value::String(member.kind_label.clone()),
    );
    object.insert(
        "year".to_string(),
        member.year.map_or(Value::Null, Value::from),
    );
    object.insert(
        "play_target".to_string(),
        member
            .play_target
            .clone()
            .map_or(Value::Null, Value::String),
    );
    Value::Object(object)
}

pub(super) fn to_json(collection: &Collection) -> Value {
    let mut object = Map::new();
    object.insert("id".to_string(), Value::String(collection.id.clone()));
    object.insert("name".to_string(), Value::String(collection.name.clone()));
    object.insert(
        "member_ids".to_string(),
        Value::Array(
            collection
                .member_ids()
                .into_iter()
                .map(|id| Value::String(id.to_string()))
                .collect(),
        ),
    );
    object.insert(
        "members".to_string(),
        Value::Array(collection.members.iter().map(member_to_json).collect()),
    );
    object.insert(
        "created_at".to_string(),
        collection.created_at.map_or(Value::Null, Value::from),
    );
    Value::Object(object)
}
