//! Configuration and daily step crossings for recurring reminders.

use std::io::ErrorKind;

use toml::Value;
use tracing::warn;

use crate::config::file::config_path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepReminder {
    pub start_steps: i64,
    pub every_steps: i64,
    pub text: String,
}

struct InvalidReminder {
    block: Option<usize>,
    field: &'static str,
    expected: &'static str,
}

pub fn load_step_reminders() -> Vec<StepReminder> {
    let Some(path) = config_path() else {
        warn!(
            "step reminders: could not resolve the config path; expected HOME or TREADMILL_CONFIG"
        );
        return Vec::new();
    };
    let raw = match std::fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            warn!(path = %path.display(), %error, "step reminders: could not read config");
            return Vec::new();
        }
    };
    let (reminders, invalid) = match parse_step_reminders(&raw) {
        Ok(parsed) => parsed,
        Err(error) => {
            warn!(path = %path.display(), span = ?error.span(), "step reminders: expected valid TOML");
            return Vec::new();
        }
    };
    for issue in invalid {
        warn!(path = %path.display(), block = issue.block, field = issue.field, expected = issue.expected,
            "step reminders: invalid config entry");
    }
    reminders
}

fn parse_step_reminders(
    raw: &str,
) -> Result<(Vec<StepReminder>, Vec<InvalidReminder>), toml::de::Error> {
    let value: Value = toml::from_str(raw)?;
    let Some(entries) = value.get("step_reminders") else {
        return Ok((Vec::new(), Vec::new()));
    };
    let Some(blocks) = entries.as_array() else {
        return Ok((
            Vec::new(),
            vec![InvalidReminder {
                block: None,
                field: "step_reminders",
                expected: "an array of tables",
            }],
        ));
    };

    let mut reminders = Vec::new();
    let mut invalid = Vec::new();
    for (index, block) in blocks.iter().enumerate() {
        match parse_block(block) {
            Ok(Some(reminder)) => reminders.push(reminder),
            Ok(None) => {}
            Err((field, expected)) => invalid.push(InvalidReminder {
                block: Some(index + 1),
                field,
                expected,
            }),
        }
    }
    Ok((reminders, invalid))
}

fn parse_block(block: &Value) -> Result<Option<StepReminder>, (&'static str, &'static str)> {
    let enabled = match block.get("enabled") {
        Some(value) => value.as_bool().ok_or(("enabled", "a boolean"))?,
        None => true,
    };
    let start_steps = block
        .get("start_steps")
        .and_then(Value::as_integer)
        .filter(|&steps| steps >= 0)
        .ok_or(("start_steps", "an integer >= 0"))?;
    let every_steps = block
        .get("every_steps")
        .and_then(Value::as_integer)
        .filter(|&steps| steps >= 1)
        .ok_or(("every_steps", "an integer >= 1"))?;
    let text = block
        .get("text")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .ok_or(("text", "a nonempty string"))?;

    Ok(enabled.then(|| StepReminder {
        start_steps,
        every_steps,
        text: text.to_owned(),
    }))
}

/// Return the last nonzero milestone in the interval (after - delta, after].
pub fn crossed_milestone(reminder: &StepReminder, steps: i64, delta: i64) -> Option<i64> {
    let start = reminder.start_steps;
    if steps < start {
        return None;
    }
    let milestone = steps - (steps - start) % reminder.every_steps;
    let before = steps.saturating_sub(delta);
    (milestone > 0 && milestone > before).then_some(milestone)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = r#"
[[step_reminders]]
start_steps = 6000
every_steps = 1000
text = "Stretch\n{steps}"
"#;

    fn reminder() -> StepReminder {
        StepReminder {
            start_steps: 6000,
            every_steps: 1000,
            text: "Stretch\n{steps}".to_owned(),
        }
    }

    #[test]
    fn reaches_first_milestone_at_or_above_start() {
        assert_eq!(crossed_milestone(&reminder(), 6000, 1), Some(6000));
        assert_eq!(crossed_milestone(&reminder(), 6003, 5), Some(6000));
    }

    #[test]
    fn does_not_repeat_a_milestone_on_next_sample() {
        assert_eq!(crossed_milestone(&reminder(), 6001, 1), None);
    }

    #[test]
    fn returns_only_the_last_crossed_milestone() {
        assert_eq!(crossed_milestone(&reminder(), 8010, 1020), Some(8000));
    }

    #[test]
    fn zero_start_never_counts_zero_as_a_milestone() {
        let reminder = StepReminder {
            start_steps: 0,
            ..reminder()
        };
        assert_eq!(crossed_milestone(&reminder, 0, 1), None);
        assert_eq!(crossed_milestone(&reminder, 1, 1), None);
        assert_eq!(crossed_milestone(&reminder, 1000, 1), Some(1000));
    }

    #[test]
    fn first_credit_only_fires_if_it_reaches_the_milestone() {
        assert_eq!(crossed_milestone(&reminder(), 5999, 5999), None);
        assert_eq!(crossed_milestone(&reminder(), 6003, 6003), Some(6000));
    }

    #[test]
    fn parses_two_blocks_with_enabled_defaulting_to_true() {
        let raw = format!("{VALID}\n{VALID}enabled = true\n");
        let (reminders, invalid) = parse_step_reminders(&raw).unwrap();
        assert!(invalid.is_empty());
        assert_eq!(reminders, [reminder(), reminder()]);
    }

    #[test]
    fn drops_disabled_blocks_after_validation() {
        let raw = format!("{VALID}enabled = false\n");
        let (reminders, invalid) = parse_step_reminders(&raw).unwrap();
        assert!(invalid.is_empty());
        assert!(reminders.is_empty());
    }

    #[test]
    fn skips_broken_blocks_beside_valid_ones() {
        for (fields, field, expected) in [
            ("enabled = 1", "enabled", "a boolean"),
            ("", "start_steps", "an integer >= 0"),
            ("start_steps = -1", "start_steps", "an integer >= 0"),
            (
                "start_steps = 6\nevery_steps = 0",
                "every_steps",
                "an integer >= 1",
            ),
            (
                "start_steps = 6\nevery_steps = 1\ntext = \"\"",
                "text",
                "a nonempty string",
            ),
            (
                "enabled = false\nstart_steps = 6\nevery_steps = 1",
                "text",
                "a nonempty string",
            ),
        ] {
            let raw = format!("{VALID}\n[[step_reminders]]\n{fields}\n{VALID}");
            let (reminders, invalid) = parse_step_reminders(&raw).unwrap();
            assert_eq!(reminders, [reminder(), reminder()]);
            assert_eq!(invalid.len(), 1);
            assert_eq!(invalid[0].block, Some(2));
            assert_eq!(invalid[0].field, field);
            assert_eq!(invalid[0].expected, expected);
        }
    }

    #[test]
    fn missing_reminders_key_is_silent() {
        let (reminders, invalid) = parse_step_reminders("goals = [8000]").unwrap();
        assert!(reminders.is_empty());
        assert!(invalid.is_empty());
    }

    #[test]
    fn rejects_non_array() {
        let (reminders, invalid) = parse_step_reminders("step_reminders = true").unwrap();
        assert!(reminders.is_empty());
        assert_eq!(invalid.len(), 1);
        assert_eq!(invalid[0].field, "step_reminders");
        assert_eq!(invalid[0].expected, "an array of tables");
    }

    #[test]
    fn non_table_entry_does_not_disable_valid_siblings() {
        let raw = r#"step_reminders = [
            { start_steps = 6000, every_steps = 1000, text = "Stretch\n{steps}" },
            1,
        ]"#;
        let (reminders, invalid) = parse_step_reminders(raw).unwrap();
        assert_eq!(reminders, [reminder()]);
        assert_eq!(invalid.len(), 1);
        assert_eq!(invalid[0].block, Some(2));
    }

    #[test]
    fn malformed_toml_rejects_the_file() {
        let raw = format!("{VALID}\n[[step_reminders]");
        assert!(parse_step_reminders(&raw).is_err());
    }
}
