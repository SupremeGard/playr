use std::rc::Rc;

use gpui_kit::{App, Window};

use crate::navigation::Page;

pub(crate) type SelectHandler = Rc<dyn Fn(Page, &mut Window, &mut App)>;
