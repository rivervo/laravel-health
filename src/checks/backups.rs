//! `BackupsCheck` and `BackupFile`.

use std::sync::OnceLock;
use std::time::UNIX_EPOCH;

use futures_util::TryStreamExt;
use laravel::storage::{self, Disk};
use laravel::time::{Dates, Timestamp};
use serde_json::json;

use crate::check::{Check, CheckOptions};
use crate::result::CheckResult;

/// Fails when the backups are missing, too few or too many, too old, too young, or too small:
/// `BackupsCheck`.
///
/// Without a disk, [`located_at`](Self::located_at) is a glob pattern of local files, such as
/// `/path/to/backups/*.zip`. With [`on_disk`](Self::on_disk), it's the directory on that disk,
/// such as the backup name that `laravel-backup` stores its zips under.
#[derive(Debug, Clone, Default)]
pub struct BackupsCheck {
    options: CheckOptions,
    located_at: Option<String>,
    disk: Option<String>,
    youngest_should_have_been_made_before: Option<Timestamp>,
    oldest_should_have_been_made_after: Option<Timestamp>,
    parse_modified_using: Option<String>,
    minimum_size_in_megabytes: u64,
    only_check_size_on_first_and_last: bool,
    minimum_number_of_backups: Option<usize>,
    maximum_number_of_backups: Option<usize>,
}

impl BackupsCheck {
    pub fn new() -> Self {
        Self::default()
    }

    /// The glob pattern of the backups, or their directory on the disk: `locatedAt($globPath)`.
    #[must_use]
    pub fn located_at(mut self, glob_path: impl Into<String>) -> Self {
        self.located_at = Some(glob_path.into());
        self
    }

    /// Reads the backups from a storage disk: `onDisk($disk)`.
    #[must_use]
    pub fn on_disk(mut self, disk: impl Into<String>) -> Self {
        self.disk = Some(disk.into());
        self
    }

    /// Reads a backup's date from its file name, without the directory and extension, in PHP's
    /// date format, such as `Y-m-d_H-i-s`: `parseModifiedFormat($format)`.
    #[must_use]
    pub fn parse_modified_format(mut self, parse_modified_format: impl Into<String>) -> Self {
        self.parse_modified_using = Some(parse_modified_format.into());
        self
    }

    /// Fails when the youngest backup was made at or before `date`:
    /// `youngestBackShouldHaveBeenMadeBefore($date)`.
    #[must_use]
    pub fn youngest_back_should_have_been_made_before(mut self, date: Timestamp) -> Self {
        self.youngest_should_have_been_made_before = Some(date);
        self
    }

    /// Fails when the oldest backup was made at or after `date`:
    /// `oldestBackShouldHaveBeenMadeAfter($date)`.
    #[must_use]
    pub fn oldest_back_should_have_been_made_after(mut self, date: Timestamp) -> Self {
        self.oldest_should_have_been_made_after = Some(date);
        self
    }

    /// Fails unless a backup is at least this big: `atLeastSizeInMb($megabytes)`. Like the PHP
    /// method's default argument, it turns [`only_check_size_on_first_and_last`](Self::only_check_size_on_first_and_last) off.
    #[must_use]
    pub fn at_least_size_in_mb(mut self, minimum_size_in_megabytes: u64) -> Self {
        self.minimum_size_in_megabytes = minimum_size_in_megabytes;
        self.only_check_size_on_first_and_last = false;
        self
    }

    /// Checks the size of the youngest and the oldest backup only:
    /// `onlyCheckSizeOnFirstAndLast($only)`.
    #[must_use]
    pub fn only_check_size_on_first_and_last(mut self, only_check_size_on_first_and_last: bool) -> Self {
        self.only_check_size_on_first_and_last = only_check_size_on_first_and_last;
        self
    }

    /// Fails with fewer than `min` or more than `max` backups: `numberOfBackups($min, $max)`.
    #[must_use]
    pub fn number_of_backups(mut self, min: Option<usize>, max: Option<usize>) -> Self {
        self.minimum_number_of_backups = min;
        self.maximum_number_of_backups = max;
        self
    }

    /// `getBackupFiles()`.
    async fn backup_files(&self) -> laravel::Result<Vec<BackupFile>> {
        let located_at = self.located_at.clone().unwrap_or_default();

        if let Some(disk_name) = &self.disk {
            let disk = storage::disk(disk_name)?;
            let mut paths: Vec<String> = disk.files(&located_at).try_collect().await?;
            paths.sort();

            return Ok(paths
                .into_iter()
                .map(|path| BackupFile::new(path, Some(disk.clone()), self.parse_modified_using.clone()))
                .collect());
        }

        if located_at.is_empty() {
            return Ok(Vec::new());
        }

        let mut paths: Vec<String> = glob::glob(&located_at)
            .map_err(|error| laravel::Error::msg(error.to_string()))?
            .filter_map(Result::ok)
            .map(|path| path.to_string_lossy().into_owned())
            .collect();
        paths.sort();

        Ok(paths
            .into_iter()
            .map(|path| BackupFile::new(path, None, self.parse_modified_using.clone()))
            .collect())
    }
}

impl Check for BackupsCheck {
    fn options(&self) -> &CheckOptions {
        &self.options
    }

    fn options_mut(&mut self) -> &mut CheckOptions {
        &mut self.options
    }

    async fn run(&self) -> laravel::Result<CheckResult> {
        let eligible_backups = self.backup_files().await?;
        let backup_count = eligible_backups.len();

        let result = CheckResult::make().meta(json!({
            "minimum_size": format!("{}MB", self.minimum_size_in_megabytes),
            "backup_count": backup_count,
        }));

        if backup_count == 0 {
            return Ok(result.failed("No backups found"));
        }

        if let Some(minimum) = self.minimum_number_of_backups.filter(|minimum| *minimum > 0)
            && backup_count < minimum
        {
            return Ok(result.failed("Not enough backups found"));
        }

        if let Some(maximum) = self.maximum_number_of_backups.filter(|maximum| *maximum > 0)
            && backup_count > maximum
        {
            return Ok(result.failed("Too many backups found"));
        }

        let mut modified = Vec::with_capacity(backup_count);
        for backup in &eligible_backups {
            modified.push(backup.last_modified().await?);
        }

        // `sortByDesc(lastModified)->first()` and `sortBy(lastModified)->first()`: the first
        // backup with the latest and with the earliest date, a backup without one sorting first.
        let youngest = first_index_by(&modified, |candidate, best| candidate > best);
        let oldest = first_index_by(&modified, |candidate, best| candidate < best);

        let date_time = |index: usize| {
            modified[index]
                .and_then(|seconds| Timestamp::from_second(seconds).ok())
                .map(|date| date.format("%Y-%m-%d %H:%M:%S"))
        };

        let result = result.append_meta(json!({
            "youngest_backup": date_time(youngest),
            "oldest_backup": date_time(oldest),
        }));

        if let Some(threshold) = self.youngest_should_have_been_made_before
            && modified[youngest].is_none_or(|seconds| seconds <= threshold.as_second())
        {
            return Ok(result.failed("The youngest backup was too old"));
        }

        if let Some(threshold) = self.oldest_should_have_been_made_after
            && modified[oldest].is_some_and(|seconds| seconds >= threshold.as_second())
        {
            return Ok(result.failed("The oldest backup was too young"));
        }

        let to_check: Vec<&BackupFile> = if self.only_check_size_on_first_and_last {
            vec![&eligible_backups[youngest], &eligible_backups[oldest]]
        } else {
            eligible_backups.iter().collect()
        };

        let minimum_size = self.minimum_size_in_megabytes * 1024 * 1024;
        let mut large_enough = false;
        for backup in to_check {
            if backup.size().await? >= minimum_size {
                large_enough = true;
                break;
            }
        }

        if !large_enough {
            return Ok(result.failed("Backups are not large enough"));
        }

        Ok(result.ok())
    }
}

/// The index of the first value that no later value `beats`.
fn first_index_by(values: &[Option<i64>], beats: impl Fn(&Option<i64>, &Option<i64>) -> bool) -> usize {
    let mut best = 0;
    for (index, value) in values.iter().enumerate().skip(1) {
        if beats(value, &values[best]) {
            best = index;
        }
    }
    best
}

/// A backup: a local file, or a file on a storage disk. `BackupFile`.
#[derive(Debug, Clone)]
pub struct BackupFile {
    path: String,
    disk: Option<Disk>,
    parse_modified_using: Option<String>,
    size: OnceLock<u64>,
    last_modified: OnceLock<Option<i64>>,
}

impl BackupFile {
    /// The backup at `path`, on `disk` or a local file without one.
    pub fn new(path: impl Into<String>, disk: Option<Disk>, parse_modified_using: Option<String>) -> Self {
        Self {
            path: path.into(),
            disk,
            parse_modified_using,
            size: OnceLock::new(),
            last_modified: OnceLock::new(),
        }
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    /// The size in bytes: `size()`.
    ///
    /// # Errors
    ///
    /// Fails when the file can't be read.
    pub async fn size(&self) -> laravel::Result<u64> {
        if let Some(size) = self.size.get() {
            return Ok(*size);
        }

        let size = match &self.disk {
            Some(disk) => disk.size(&self.path).await?,
            None => std::fs::metadata(&self.path)?.len(),
        };

        Ok(*self.size.get_or_init(|| size))
    }

    /// When the backup was made, as a unix timestamp: from the file name with a
    /// `parse_modified_format` (`None` when the name doesn't match it), or the file's
    /// modification time. `lastModified()`.
    ///
    /// # Errors
    ///
    /// Fails when the file can't be read.
    pub async fn last_modified(&self) -> laravel::Result<Option<i64>> {
        if let Some(format) = &self.parse_modified_using {
            let file_name = self.path.rsplit('/').next().unwrap_or(&self.path);
            let file_name = file_name.split('.').next().unwrap_or(file_name);

            return Ok(parse_php_date(format, file_name, laravel::now().timestamp()));
        }

        if let Some(last_modified) = self.last_modified.get() {
            return Ok(*last_modified);
        }

        let modified = match &self.disk {
            Some(disk) => disk.last_modified(&self.path).await?,
            None => Some(std::fs::metadata(&self.path)?.modified()?),
        };
        let seconds = modified
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|duration| duration.as_secs() as i64);

        Ok(*self.last_modified.get_or_init(|| seconds))
    }
}

/// `Carbon::createFromFormat($format, $value)->timestamp` in UTC, `None` when `value` doesn't
/// match. Supports the format characters `d j m n Y y H G h g i s A a U`, `\` escapes, `!` and
/// `|`, and literal characters. As in PHP, the fields the format doesn't set come from `now`, or
/// are zero when the format sets another time field or has `!` or `|`.
pub(crate) fn parse_php_date(format: &str, value: &str, now: Timestamp) -> Option<i64> {
    let now = now.to_zoned_datetime(laravel::time::tz::TimeZone::UTC);
    let mut year: Option<i64> = None;
    let mut month: Option<i64> = None;
    let mut day: Option<i64> = None;
    let mut hour: Option<i64> = None;
    let mut minute: Option<i64> = None;
    let mut second: Option<i64> = None;
    let mut meridiem: Option<bool> = None;
    let mut reset = false;
    let mut unix: Option<i64> = None;

    let input = value.as_bytes();
    let mut position = 0;
    let mut chars = format.chars();

    // `min` to `max` digits (any number without a `max`).
    let number = |position: &mut usize, min: usize, max: usize| -> Option<i64> {
        let start = *position;
        let mut end = start;
        while end < input.len() && input[end].is_ascii_digit() && (max == 0 || end - start < max) {
            end += 1;
        }
        if end - start < min {
            return None;
        }
        *position = end;
        std::str::from_utf8(&input[start..end]).ok()?.parse().ok()
    };

    while let Some(character) = chars.next() {
        match character {
            'd' | 'j' => day = Some(number(&mut position, if character == 'd' { 2 } else { 1 }, 2)?),
            'm' | 'n' => month = Some(number(&mut position, if character == 'm' { 2 } else { 1 }, 2)?),
            'Y' => year = Some(number(&mut position, 1, 4)?),
            'y' => {
                let short = number(&mut position, 2, 2)?;
                year = Some(if short < 70 { 2000 + short } else { 1900 + short });
            }
            'H' | 'G' | 'h' | 'g' => {
                hour = Some(number(
                    &mut position,
                    if matches!(character, 'H' | 'h') { 2 } else { 1 },
                    2,
                )?);
            }
            'i' => minute = Some(number(&mut position, 2, 2)?),
            's' => second = Some(number(&mut position, 2, 2)?),
            'A' | 'a' => {
                let text = std::str::from_utf8(input.get(position..position + 2)?).ok()?;
                meridiem = Some(match text.to_ascii_lowercase().as_str() {
                    "am" => false,
                    "pm" => true,
                    _ => return None,
                });
                position += 2;
            }
            'U' => unix = Some(number(&mut position, 1, 0)?),
            '!' | '|' => reset = true,
            '\\' => {
                let literal = chars.next()?;
                let mut buffer = [0; 4];
                let literal = literal.encode_utf8(&mut buffer).as_bytes();
                if !input[position..].starts_with(literal) {
                    return None;
                }
                position += literal.len();
            }
            literal => {
                let mut buffer = [0; 4];
                let literal = literal.encode_utf8(&mut buffer).as_bytes();
                if !input[position..].starts_with(literal) {
                    return None;
                }
                position += literal.len();
            }
        }
    }

    if position != input.len() {
        return None;
    }

    if let Some(unix) = unix {
        return Some(unix);
    }

    if let (Some(is_pm), Some(value)) = (meridiem, hour) {
        if !(1..=12).contains(&value) {
            return None;
        }
        hour = Some(match (is_pm, value) {
            (false, 12) => 0,
            (true, 12) => 12,
            (true, value) => value + 12,
            (false, value) => value,
        });
    }

    let time_given = hour.is_some() || minute.is_some() || second.is_some();
    let (default_year, default_month, default_day) = if reset {
        (1970, 1, 1)
    } else {
        (i64::from(now.year()), i64::from(now.month()), i64::from(now.day()))
    };
    let (default_hour, default_minute, default_second) = if reset || time_given {
        (0, 0, 0)
    } else {
        (i64::from(now.hour()), i64::from(now.minute()), i64::from(now.second()))
    };

    let date = laravel::time::civil::date(i16::try_from(year.unwrap_or(default_year)).ok()?, 1, 1);
    // PHP overflows out-of-range fields into the next ones, as `checked_add` does with spans.
    let date_time = date
        .to_datetime(laravel::time::civil::Time::midnight())
        .checked_add(
            laravel::time::Span::new()
                .try_months(month.unwrap_or(default_month) - 1)
                .ok()?
                .try_days(day.unwrap_or(default_day) - 1)
                .ok()?
                .try_hours(hour.unwrap_or(default_hour))
                .ok()?
                .try_minutes(minute.unwrap_or(default_minute))
                .ok()?
                .try_seconds(second.unwrap_or(default_second))
                .ok()?,
        )
        .ok()?;

    Some(
        date_time
            .to_zoned_datetime(laravel::time::tz::TimeZone::UTC)
            .ok()?
            .timestamp()
            .as_second(),
    )
}

#[cfg(test)]
mod tests {
    use laravel::time::Timestamp;

    use super::{first_index_by, parse_php_date};

    fn at(date: &str) -> i64 {
        date.parse::<Timestamp>().unwrap().as_second()
    }

    #[test]
    fn it_parses_php_date_formats() {
        let now: Timestamp = "2026-12-02T10:20:30Z".parse().unwrap();

        assert_eq!(
            parse_php_date("Y-m-d_H-i-s", "2024-01-05_13-45-10", now),
            Some(at("2024-01-05T13:45:10Z"))
        );
        assert_eq!(
            parse_php_date("Y-m-d-H-i-s", "2024-01-05-13-45-10", now),
            Some(at("2024-01-05T13:45:10Z"))
        );
        assert_eq!(
            parse_php_date("\\b\\a\\c\\k\\u\\p_Ymd_His", "backup_20240101_120000", now),
            Some(at("2024-01-01T12:00:00Z"))
        );
        // Without time fields, the time is now's; with one, the others are zero.
        assert_eq!(
            parse_php_date("Y-m-d", "2024-01-05", now),
            Some(at("2024-01-05T10:20:30Z"))
        );
        assert_eq!(
            parse_php_date("Y-m-d H", "2024-01-05 07", now),
            Some(at("2024-01-05T07:00:00Z"))
        );
        assert_eq!(
            parse_php_date("!Y-m-d", "2024-01-05", now),
            Some(at("2024-01-05T00:00:00Z"))
        );
        assert_eq!(parse_php_date("Y-m-d", "not-a-date", now), None);
        assert_eq!(parse_php_date("Y-m-d", "2024-01-05-extra", now), None);
    }

    #[test]
    fn it_finds_the_first_youngest_and_oldest() {
        let values = [Some(5), Some(9), None, Some(9), Some(1)];

        assert_eq!(first_index_by(&values, |a, b| a > b), 1);
        assert_eq!(first_index_by(&values, |a, b| a < b), 2);
    }
}
