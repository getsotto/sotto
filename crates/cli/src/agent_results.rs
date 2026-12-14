//! Numeric summaries from a bounded subset of plain-text test reporter output.
//!
//! Child output is untrusted. These counts describe the recognised report and do not
//! establish that tests ran or that the process succeeded.

use serde::Serialize;

const MAX_LINE_BYTES: usize = 1024;
const MAX_COUNT: u32 = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TestSummary {
    pub passed: u32,
    pub failed: u32,
    pub skipped: u32,
}

impl TestSummary {
    const EMPTY: Self = Self {
        passed: 0,
        failed: 0,
        skipped: 0,
    };

    // The fields contain at most four individually capped counters combined.
    fn total(&self) -> u32 {
        self.passed + self.failed + self.skipped
    }
}

/// Incrementally recognise complete test reports using a bounded line buffer.
#[derive(Default)]
pub struct SummaryParser {
    line: Vec<u8>,
    oversized: bool,
    report: Report,
}

#[derive(Default)]
enum Report {
    #[default]
    Empty,
    Cargo {
        counts: TestSummary,
        pending_suite: Option<u32>,
    },
    Terminal(TestSummary),
    Playwright {
        counts: TestSummary,
        expected: u32,
        next: u8,
    },
    Invalid,
}

enum Record {
    Other,
    Invalid,
    CargoStart(u32),
    CargoResult(TestSummary, u32),
    Terminal(TestSummary),
    PlaywrightStart(u32),
    PlaywrightCount(u8, u32),
}

impl SummaryParser {
    pub fn push(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if matches!(self.report, Report::Invalid) {
                break;
            }
            if byte == b'\n' {
                self.end_line();
            } else if self.line.len() == MAX_LINE_BYTES {
                self.oversized = true;
            } else {
                self.line.push(byte);
            }
        }
    }

    #[cfg(test)]
    fn finish(self) -> Option<TestSummary> {
        self.finish_stream().ok().flatten()
    }

    // Distinguish an unrelated stream from a conflicting or incomplete report.
    pub(crate) fn finish_stream(mut self) -> Result<Option<TestSummary>, ()> {
        self.end_line();
        match self.report {
            Report::Cargo {
                counts,
                pending_suite: None,
            }
            | Report::Terminal(counts) => Ok(Some(counts)),
            Report::Playwright {
                counts, expected, ..
            } if counts.total() == expected => Ok(Some(counts)),
            Report::Empty => Ok(None),
            _ => Err(()),
        }
    }

    fn end_line(&mut self) {
        if self.line.is_empty() || matches!(self.report, Report::Invalid) {
            return;
        }
        let (text, complete) = match std::str::from_utf8(&self.line) {
            Ok(text) => (text, !self.oversized),
            Err(error) => (
                std::str::from_utf8(&self.line[..error.valid_up_to()]).unwrap_or_default(),
                false,
            ),
        };
        let text = text
            .strip_suffix('\r')
            .unwrap_or(text)
            .trim_matches([' ', '\t']);
        let record = parse_record(text, matches!(self.report, Report::Playwright { .. }));
        self.line.clear();
        self.oversized = false;
        match record {
            Record::Other => {}
            _ if !complete => self.report = Report::Invalid,
            record => self.apply(record),
        }
    }

    fn apply(&mut self, record: Record) {
        match (&mut self.report, record) {
            (report @ Report::Empty, Record::CargoStart(expected)) => {
                *report = Report::Cargo {
                    counts: TestSummary::EMPTY,
                    pending_suite: Some(expected),
                };
            }
            (Report::Cargo { pending_suite, .. }, Record::CargoStart(expected))
                if pending_suite.is_none() =>
            {
                *pending_suite = Some(expected);
            }
            (report @ Report::Empty, Record::CargoResult(counts, _)) => {
                *report = Report::Cargo {
                    counts,
                    pending_suite: None,
                };
            }
            (
                Report::Cargo {
                    counts,
                    pending_suite,
                },
                Record::CargoResult(suite, total),
            ) if pending_suite.is_none_or(|expected| expected == total)
                && counts.total() + suite.total() <= MAX_COUNT =>
            {
                counts.passed += suite.passed;
                counts.failed += suite.failed;
                counts.skipped += suite.skipped;
                *pending_suite = None;
            }
            (report @ Report::Empty, Record::Terminal(counts)) => {
                *report = Report::Terminal(counts);
            }
            (report @ Report::Empty, Record::PlaywrightStart(expected)) => {
                *report = Report::Playwright {
                    counts: TestSummary::EMPTY,
                    expected,
                    next: 0,
                };
            }
            (
                Report::Playwright {
                    counts,
                    expected,
                    next,
                },
                Record::PlaywrightCount(column, value),
            ) if column >= *next && counts.total() + value <= *expected => {
                match column {
                    0 => counts.failed = value,
                    1 => counts.skipped = value,
                    _ => counts.passed = value,
                }
                *next = column + 1;
            }
            _ => self.report = Report::Invalid,
        }
    }
}

fn parse_record(line: &str, playwright: bool) -> Record {
    if let Some(result) = line.strip_prefix("test result:") {
        return cargo_result(result.trim_start_matches(' ')).unwrap_or(Record::Invalid);
    }
    if let Some(suite) = line.strip_prefix("running ") {
        if suite.ends_with(" test") || suite.ends_with(" tests") {
            return named_count(suite, "test", "tests").map_or(Record::Invalid, Record::CargoStart);
        }
    }
    if let Some(header) = line.strip_prefix("Running ") {
        if header.contains(" test") && header.contains(" using ") {
            let total = header.split_once(" using ").and_then(|(tests, workers)| {
                let total = named_count(tests, "test", "tests")?;
                let workers = named_count(workers, "worker", "workers")?;
                (total > 0 && workers > 0).then_some(total)
            });
            return total.map_or(Record::Invalid, Record::PlaywrightStart);
        }
    }
    if let Some(tests) = line.strip_prefix("Tests:") {
        return jest(tests.trim_start_matches([' ', '\t']))
            .map_or(Record::Invalid, Record::Terminal);
    }
    if let Some(tests) = line.strip_prefix("Tests ") {
        return vitest(tests.trim_start_matches(' ')).map_or(Record::Invalid, Record::Terminal);
    }
    if let Some(tail) = numeric_tail(line) {
        if tail.starts_with("tests completed") || tail.starts_with("test completed") {
            return gradle(line).map_or(Record::Invalid, Record::Terminal);
        }
    }

    let undecorated = line.trim_start_matches('=').trim_start_matches(' ');
    let pytest_label = numeric_tail(undecorated)
        .and_then(|tail| tail.split([' ', ',']).next())
        .is_some_and(|label| {
            matches!(
                label,
                "failed"
                    | "passed"
                    | "skipped"
                    | "deselected"
                    | "warning"
                    | "warnings"
                    | "error"
                    | "errors"
                    | "xfailed"
                    | "xpassed"
                    | "rerun"
                    | "reruns"
            )
        });
    if undecorated.starts_with("no tests ran")
        || pytest_label && (line.starts_with('=') || line.contains(" in ") || line.contains(", "))
    {
        return pytest(line).map_or(Record::Invalid, Record::Terminal);
    }

    if playwright {
        if let Some(tail) = numeric_tail(line) {
            let label = tail.split_once(' ').map_or(tail, |(label, _)| label);
            if matches!(
                label,
                "failed"
                    | "skipped"
                    | "passed"
                    | "did"
                    | "interrupted"
                    | "flaky"
                    | "error"
                    | "errors"
            ) {
                return playwright_count(line).unwrap_or(Record::Invalid);
            }
        }
    }
    Record::Other
}

fn cargo_result(line: &str) -> Option<Record> {
    let (status, line) = line.split_once(". ")?;
    let (passed, line) = line.split_once(" passed; ")?;
    let (failed, line) = line.split_once(" failed; ")?;
    let (ignored, line) = line.split_once(" ignored; ")?;
    let (measured, line) = line.split_once(" measured; ")?;
    let (filtered, duration) = line.split_once(" filtered out")?;
    let counts = TestSummary {
        passed: count(passed)?,
        failed: count(failed)?,
        skipped: count(ignored)?,
    };
    let total = counts.total() + count(measured)?;
    count(filtered)?;
    if status != if counts.failed == 0 { "ok" } else { "FAILED" }
        || total > MAX_COUNT
        || !(duration.is_empty() || decimal_duration(duration.strip_prefix("; finished in ")?, "s"))
    {
        return None;
    }
    Some(Record::CargoResult(counts, total))
}

const JEST_FIELDS: &[&str] = &["failed", "skipped", "todo", "passed"];
const VITEST_FIELDS: &[&str] = &["failed", "passed", "skipped", "todo"];
const PYTEST_FIELDS: &[&str] = &["failed", "passed", "skipped", "deselected", "warnings"];

fn jest(line: &str) -> Option<TestSummary> {
    let (fields, total) = line.rsplit_once(", ").unwrap_or(("", line));
    let total = count(total.strip_suffix(" total")?)?;
    let counts = if fields.is_empty() {
        // Only a bare zero total is a complete report.
        (line == "0 total").then_some(TestSummary::EMPTY)?
    } else {
        labelled_counts(fields, ", ", JEST_FIELDS)?
    };
    (counts.total() == total).then_some(counts)
}

fn vitest(line: &str) -> Option<TestSummary> {
    let (fields, total) = line.split_once(" (")?;
    let total = count(total.strip_suffix(')')?)?;
    let counts = labelled_counts(fields, " | ", VITEST_FIELDS)?;
    (counts.total() == total).then_some(counts)
}

fn pytest(line: &str) -> Option<TestSummary> {
    let text = if line.starts_with('=') {
        line.trim_start_matches('=')
            .strip_prefix(' ')?
            .trim_end_matches('=')
            .strip_suffix(' ')?
    } else {
        line
    };
    if line.starts_with('=') && !line.ends_with('=') {
        return None;
    }
    let (fields, duration) = text.split_once(" in ")?;
    if !decimal_duration(duration, "s") {
        return None;
    }
    if fields == "no tests ran" {
        return Some(TestSummary::EMPTY);
    }
    let counts = labelled_counts(fields, ", ", PYTEST_FIELDS)?;
    // Warnings and deselection do not establish that any test had an outcome.
    (counts.total() > 0).then_some(counts)
}

fn labelled_counts(text: &str, delimiter: &str, fields: &[&str]) -> Option<TestSummary> {
    let mut remaining = fields.iter();
    let mut counts = TestSummary::EMPTY;
    for field in text.split(delimiter) {
        let (value, label) = split_count(field)?;
        let label = match (value, label) {
            (1, "warning") => "warnings",
            (1, "warnings") | (0 | 2.., "warning") => return None,
            (_, label) => label,
        };
        if !remaining.any(|expected| *expected == label) {
            return None;
        }
        match label {
            "passed" => counts.passed = value,
            "failed" => counts.failed = value,
            "skipped" | "todo" => counts.skipped += value,
            _ => {}
        }
    }
    (counts.total() <= MAX_COUNT).then_some(counts)
}

fn gradle(line: &str) -> Option<TestSummary> {
    let (total, line) = line.split_once(" completed, ")?;
    let total = named_count(total, "test", "tests")?;
    let (failed, skipped) = match line.split_once(", ") {
        Some((failed, skipped)) => (failed, count(skipped.strip_suffix(" skipped")?)?),
        None => (line, 0),
    };
    let failed = count(failed.strip_suffix(" failed")?)?;
    // The plain reporter emits the final count line for failed test tasks.
    (failed > 0 && failed + skipped <= total).then(|| TestSummary {
        passed: total - failed - skipped,
        failed,
        skipped,
    })
}

fn playwright_count(line: &str) -> Option<Record> {
    let (value, label) = split_count(line)?;
    if value == 0 {
        return None;
    }
    let column = match label {
        "failed" => 0,
        "skipped" => 1,
        _ => {
            let duration = label.strip_prefix("passed (")?.strip_suffix(')')?;
            if !["ms", "s", "m", "h"]
                .iter()
                .any(|unit| decimal_duration(duration, unit))
            {
                return None;
            }
            2
        }
    };
    Some(Record::PlaywrightCount(column, value))
}

fn numeric_tail(line: &str) -> Option<&str> {
    let (number, tail) = line.split_once(' ')?;
    let starts_like_number = number
        .as_bytes()
        .first()
        .is_some_and(|byte| matches!(byte, b'0'..=b'9' | b'-' | b'+'));
    starts_like_number.then_some(tail)
}

fn named_count(line: &str, singular: &str, plural: &str) -> Option<u32> {
    let (value, name) = split_count(line)?;
    (name == if value == 1 { singular } else { plural }).then_some(value)
}

fn split_count(line: &str) -> Option<(u32, &str)> {
    let (value, label) = line.split_once(' ')?;
    Some((count(value)?, label))
}

fn count(value: &str) -> Option<u32> {
    if !digits(value) || value.starts_with('0') && value.len() > 1 {
        return None;
    }
    value.parse().ok().filter(|value| *value <= MAX_COUNT)
}

fn decimal_duration(value: &str, unit: &str) -> bool {
    value.strip_suffix(unit).is_some_and(|number| {
        let (whole, fraction) = number.split_once('.').unwrap_or((number, "0"));
        digits(whole) && digits(fraction)
    })
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(passed: u32, failed: u32, skipped: u32) -> Option<TestSummary> {
        Some(TestSummary {
            passed,
            failed,
            skipped,
        })
    }

    fn parse(text: &str) -> Option<TestSummary> {
        let mut parser = SummaryParser::default();
        parser.push(text.as_bytes());
        parser.finish()
    }

    #[test]
    fn aggregates_cargo_suites_and_checks_announced_suite_sizes() {
        let text = concat!(
            "running 3 tests\n",
            "test result: ok. 2 passed; 0 failed; 1 ignored; 0 measured; 5 filtered out; finished in 0.02s\n",
            "running 2 tests\n",
            "test result: FAILED. 0 passed; 1 failed; 0 ignored; 1 measured; 0 filtered out\n",
        );
        assert_eq!(parse(text), summary(2, 1, 1));
        assert_eq!(
            parse(&text.replace("running 2 tests", "running 4 tests")),
            None
        );
        assert_eq!(parse(&format!("{text}running 2 tests\n")), None);
        assert_eq!(
            parse("test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n"),
            summary(0, 0, 0)
        );
    }

    #[test]
    fn recognises_checked_terminal_summaries() {
        for (text, expected) in [
            ("================ 1 failed, 2 passed, 1 skipped, 3 deselected, 1 warning in 0.12s ================\n", summary(2, 1, 1)),
            ("2 passed, 2 warnings in 0.05s", summary(2, 0, 0)),
            ("no tests ran in 0.01s\n", summary(0, 0, 0)),
            ("Tests:       1 failed, 1 skipped, 1 todo, 3 passed, 6 total\n", summary(3, 1, 2)),
            ("Tests:       0 total\n", summary(0, 0, 0)),
            ("      Tests  1 failed | 2 passed | 1 skipped | 1 todo (5)\n", summary(2, 1, 2)),
            ("      Tests  2 passed (2)\n", summary(2, 0, 0)),
            ("5 tests completed, 1 failed, 2 skipped\n", summary(2, 1, 2)),
            ("1 test completed, 1 failed\n", summary(0, 1, 0)),
        ] {
            assert_eq!(parse(text), expected, "{text}");
        }
    }

    #[test]
    fn playwright_requires_an_announced_total_and_matching_ordered_counts() {
        let text = concat!(
            "Running 6 tests using 3 workers\n",
            "  1 failed\n",
            "    [chromium] › tests/example.spec.ts:1:1 › example\n",
            "  2 skipped\n",
            "  3 passed (4.6s)\n",
        );
        assert_eq!(parse(text), summary(3, 1, 2));
        assert_eq!(
            parse("Running 1 test using 1 worker\n  1 passed (50ms)\n"),
            summary(1, 0, 0),
        );
        assert_eq!(
            parse("Running 1 test using 1 worker\n  1 failed\n"),
            summary(0, 1, 0)
        );
        for malformed in [
            "  3 passed (4.6s)\n",
            "Running 6 tests using 3 workers\n  3 passed (4.6s)\n",
            "Running 2 tests using 1 worker\n  1 skipped\n  1 skipped\n",
            "Running 3 tests using 1 worker\n  1 failed\n  1 did not run\n  1 passed (1s)\n",
            "Running 2 tests using 1 worker\n  1 flaky\n  1 passed (1s)\n",
            "Running 2 tests using 1 worker\n  1 interrupted\n  1 passed (1s)\n",
            "Running 1 test using 1 worker\n  1 passed (1s)\n  1 error was not a part of any test, see above for details\n",
        ] {
            assert_eq!(parse(malformed), None, "{malformed}");
        }
    }

    #[test]
    fn accepts_fragmented_bytes_and_serialises_only_counts() {
        let text = "Private log: café\r\nTests: 1 skipped, 2 passed, 3 total\r\n";
        for chunk_size in [1, 2, 7, text.len()] {
            let mut parser = SummaryParser::default();
            for chunk in text.as_bytes().chunks(chunk_size) {
                parser.push(chunk);
            }
            assert_eq!(
                serde_json::to_value(parser.finish().unwrap()).unwrap(),
                serde_json::json!({"passed": 2, "failed": 0, "skipped": 1}),
            );
        }
    }

    #[test]
    fn rejects_malformed_ambiguous_and_partial_reports() {
        for text in [
            "log Tests: 2 passed, 2 total",
            "{\"passed\": 2, \"failed\": 0, \"skipped\": 0}",
            "Tests: 1 failed, 2 passed, 4 total",
            "Tests: 1 passed, 1 passed, 2 total",
            "Tests: 1 passed, 1 failed, 2 total",
            "Tests: 2 of 5 total",
            "Tests: 5 total",
            "Tests: +1 passed, 1 total",
            "Tests: 01 passed, 1 total",
            "Tests: 1 passed, 1 tota",
            "Tests  2 passed (3)",
            "Tests  2 passed (2) untrusted suffix",
            "1 passed, 1 error in 1.0s",
            "1 xfailed, 2 passed in 1.0s",
            "1 passed, 1 warning, 2 warnings in 1s",
            "=== 1 passed in 0.01s",
            "3 tests completed",
            "3 tests completed, 2 failed, 2 skipped",
            "3 tests completed, 1 skipped, 1 failed",
            "test result: ok. 1 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out",
            "test result: FAILED. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out",
            "test result: ok. 1 passed; 0 failed; 0 ignored",
            "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.s",
            "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\ntest result: FAILED.",
            "Tests: 2 passed, 2 total\nTests: 2 passed, 2 total",
            "Tests: 2 passed, 2 total\n2 passed in 2s",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn enforces_count_and_line_limits_without_accepting_truncated_prefixes() {
        assert_eq!(
            parse("Tests: 1000000 passed, 1000000 total"),
            summary(MAX_COUNT, 0, 0)
        );
        for text in [
            "Tests: 1000001 passed, 1000001 total",
            "Tests  4294967296 passed (4294967296)",
            "1000000 passed, 1 skipped in 1s",
            concat!(
                "test result: ok. 1000000 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n",
                "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n",
            ),
        ] {
            assert_eq!(parse(text), None, "{text}");
        }

        let report = "Tests: 1 passed, 1 total";
        let at_limit = format!("{report}{}", " ".repeat(MAX_LINE_BYTES - report.len()));
        assert_eq!(parse(&at_limit), summary(1, 0, 0));
        assert_eq!(parse(&format!("{at_limit}x")), None);
        assert_eq!(
            parse(&format!("{}{report}x\n{report}", "x".repeat(8192))),
            summary(1, 0, 0)
        );

        let mut parser = SummaryParser::default();
        parser.push(report.as_bytes());
        parser.push(b"\xff\n");
        assert_eq!(parser.finish(), None);
    }
}
