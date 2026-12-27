//! Values an expression gave that outlive it: what a `compute` line keeps, and what a `return`
//! gives. They are plain data, independent of the JavaScript engine.

/// Data an expression gave, as a copy that nothing changes.
///
/// The objects in it are held in one list rather than in each other, so that one held in several
/// places stays one object. A copy for each place could take forever to make.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct KeptValue {
    /// Each comes after the ones it holds, so none holds itself.
    objects: Vec<KeptObject>,
    root: KeptPart,
}

/// A value in a [`KeptValue`].
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) enum KeptPart {
    #[default]
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    /// Its decimal digits, as it may be of any size.
    BigInt(String),
    String(String),
    /// A string that is not valid Unicode, such as half of an emoji (`text[0]`), in UTF-16.
    IllFormedString(Vec<u16>),
    /// An object, by its index in the [`KeptValue`].
    Object(usize),
}

/// An object in a [`KeptValue`].
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum KeptObject {
    List(Vec<KeptPart>),
    /// The properties of a plain object, in their order.
    Map(Vec<(String, KeptPart)>),
    Temporal(KeptTemporal),
}

/// A value of `Temporal`, as what makes an equal one.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum KeptTemporal {
    Instant {
        /// Decimal digits.
        epoch_nanoseconds: String,
    },
    /// Not kept as text, which rounds the offset of a time zone to minutes.
    ZonedDateTime {
        /// Decimal digits.
        epoch_nanoseconds: String,
        time_zone: String,
        calendar: String,
    },
    /// From the years to the nanoseconds. Not kept as text, which writes 1500 milliseconds as 1.5
    /// seconds.
    Duration([f64; 10]),
    /// A date or a time without a time zone, as `toString()` writes it.
    Plain { kind: PlainKind, text: String },
}

/// The types of `Temporal` without a time zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlainKind {
    Date,
    DateTime,
    Time,
    YearMonth,
    MonthDay,
}

impl KeptValue {
    /// `root`, and the objects it leads to, each after the ones it holds.
    pub(crate) fn new(objects: Vec<KeptObject>, root: KeptPart) -> Self {
        Self { objects, root }
    }

    pub(crate) fn objects(&self) -> &[KeptObject] {
        &self.objects
    }

    pub(crate) fn root(&self) -> &KeptPart {
        &self.root
    }
}

#[cfg(test)]
impl From<i32> for KeptValue {
    fn from(n: i32) -> Self {
        Self::new(Vec::new(), KeptPart::Number(n.into()))
    }
}
