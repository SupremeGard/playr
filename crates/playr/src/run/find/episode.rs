use crate::error::{Error, Result};
use crate::search::Hit;

pub(in crate::run) fn pick_index(hits: &[Hit], wanted: Option<u32>) -> Result<usize> {
    let Some(number) = wanted else {
        return Ok(0);
    };

    let index = usize::try_from(number)
        .ok()
        .and_then(|n| n.checked_sub(1))
        .ok_or(Error::InvalidPick { pick: number })?;

    if hits.get(index).is_some() {
        Ok(index)
    } else {
        Err(Error::PickOutOfRange {
            pick: number,
            available: hits.len(),
        })
    }
}
