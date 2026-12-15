use super::data::Data;
use super::engine::Engine;

use std::cell::RefCell;
use std::rc::Rc;

#[derive(Debug, Clone)]
pub struct Store {
    pub engine: Engine,
    /// Shared with the native functions the runner defines in its JS context (args, `lines`,
    /// `self`, `prev`, `next`), which all run on the runner's thread: the runner is `!Send`.
    /// Never hold a borrow while JS runs, since JS may borrow it again.
    pub data: Rc<RefCell<Data>>,
}

impl Store {
    pub fn new(engine: Engine, data: Data) -> Store {
        Store {
            engine,
            data: Rc::new(RefCell::new(data)),
        }
    }
}
