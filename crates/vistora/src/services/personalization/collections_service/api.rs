use super::super::super::error::Result;
use super::super::super::{MediaRef, ProfileContext};
use super::model::{Collection, MoveDirection};
use super::store::{
    create_in, create_with_member_in, delete_in, move_member_in, remove_member_in, rename_in,
    toggle_member_in, with_mutation_path,
};

pub(crate) fn create(ctx: &ProfileContext, name: &str) -> Result<Collection> {
    with_mutation_path(ctx, |path| create_in(path, name))
}

pub(crate) fn create_with_member(
    ctx: &ProfileContext,
    name: &str,
    media: &MediaRef,
) -> Result<Collection> {
    with_mutation_path(ctx, |path| create_with_member_in(path, name, media))
}

pub(crate) fn rename(ctx: &ProfileContext, id: &str, name: &str) -> Result<Collection> {
    with_mutation_path(ctx, |path| rename_in(path, id, name))
}

pub(crate) fn delete(ctx: &ProfileContext, id: &str) -> Result<()> {
    with_mutation_path(ctx, |path| delete_in(path, id))
}

pub(crate) fn remove_member(ctx: &ProfileContext, id: &str, member_id: &str) -> Result<Collection> {
    with_mutation_path(ctx, |path| remove_member_in(path, id, member_id))
}

pub(crate) fn move_member(
    ctx: &ProfileContext,
    id: &str,
    member_id: &str,
    direction: MoveDirection,
) -> Result<Collection> {
    with_mutation_path(ctx, |path| move_member_in(path, id, member_id, direction))
}

pub(crate) fn toggle_member(
    ctx: &ProfileContext,
    id: &str,
    media: &MediaRef,
) -> Result<Collection> {
    with_mutation_path(ctx, |path| toggle_member_in(path, id, media))
}
