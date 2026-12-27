use serde::{Deserialize, Serialize, de};
use std::time::Duration;

/// A wait line: the dialogue goes on by itself once this much of its time has passed. Written
/// as seconds, such as `wait: 0.5`.
///
/// It is at least [`Wait::MIN`], so that a loop of waits cannot run without end within one
/// step of the host's time.
#[derive(Debug, PartialEq, Eq, Hash, Clone, Copy)]
pub struct Wait(Duration);

/// The duration is below [`Wait::MIN`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("wait must be at least {} seconds", Wait::MIN.as_secs_f64())]
pub struct WaitTooShortError;

impl Wait {
    /// The shortest wait: a millisecond.
    pub const MIN: Duration = Duration::from_millis(1);

    pub fn new(duration: Duration) -> Result<Self, WaitTooShortError> {
        if duration < Self::MIN {
            return Err(WaitTooShortError);
        }
        Ok(Self(duration))
    }

    pub const fn as_duration(self) -> Duration {
        self.0
    }
}

impl Serialize for Wait {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.as_secs_f64().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Wait {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let seconds = f64::deserialize(deserializer)?;
        // Compared before it is rounded to nanoseconds, as the schema does.
        if seconds < Self::MIN.as_secs_f64() {
            return Err(de::Error::custom(format!(
                "{WaitTooShortError}, but it is {seconds}"
            )));
        }
        Duration::try_from_secs_f64(seconds)
            .map(Self)
            .map_err(|error| de::Error::custom(format!("invalid wait {seconds}: {error}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_are_read_and_written() {
        for (yaml, millis) in [("0.5", 500), ("2", 2000), ("0.001", 1)] {
            let wait: Wait = serde_yaml::from_str(yaml).unwrap();
            assert_eq!(wait.as_duration(), Duration::from_millis(millis));
            let written = serde_yaml::to_string(&wait).unwrap();
            assert_eq!(serde_yaml::from_str::<Wait>(&written).unwrap(), wait);
        }
        assert_eq!(Wait::new(Duration::ZERO), Err(WaitTooShortError));
    }

    #[test]
    fn invalid_seconds_say_why() {
        for (yaml, expected) in [
            ("0", "wait must be at least 0.001 seconds, but it is 0"),
            ("-1", "wait must be at least 0.001 seconds, but it is -1"),
            (".nan", "invalid wait NaN"),
            (".inf", "invalid wait inf"),
            ("soon", "invalid type"),
        ] {
            let error = serde_yaml::from_str::<Wait>(yaml).unwrap_err().to_string();
            assert!(error.contains(expected), "{yaml}: {error}");
        }
    }
}
