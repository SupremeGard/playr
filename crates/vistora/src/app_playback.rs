mod embedded;
mod embedded_html;
#[cfg(feature = "vistora-tests")]
mod embedded_html_test_hook;
mod embedded_remote;
mod external;
mod routing;
mod serve;

#[cfg(feature = "vistora-tests")]
#[path = "app_serve_test.rs"]
pub(crate) mod test_serve;

#[cfg(test)]
use self::routing::{serve_failure_message, too_large_serve_message, unplayed_reason};

#[cfg(test)]
mod tests;
