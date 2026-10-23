use ai_history_core::{CoreError, CoreResult};
use rusqlite::{types::Type, Row};
use serde::de::DeserializeOwned;
use std::error::Error;
use std::fmt::Display;
use std::str::FromStr;

pub(super) fn read_id<T>(row: &Row<'_>, column: usize) -> rusqlite::Result<T>
where
    T: FromStr,
    T::Err: Display,
{
    row.get::<_, String>(column)?.parse::<T>().map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            Type::Text,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                error.to_string(),
            )),
        )
    })
}

pub(super) fn read_optional_id<T>(row: &Row<'_>, column: usize) -> rusqlite::Result<Option<T>>
where
    T: FromStr,
    T::Err: Display,
{
    row.get::<_, Option<String>>(column)?
        .map(|value| {
            value.parse::<T>().map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    column,
                    Type::Text,
                    Box::new(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        error.to_string(),
                    )),
                )
            })
        })
        .transpose()
}

pub(super) fn read_json<T: DeserializeOwned>(row: &Row<'_>, column: usize) -> rusqlite::Result<T> {
    serde_json::from_str(&row.get::<_, String>(column)?).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(error))
    })
}

pub(super) fn read_nonnegative<T>(row: &Row<'_>, column: usize) -> rusqlite::Result<T>
where
    T: TryFrom<i64>,
    T::Error: Error + Send + Sync + 'static,
{
    T::try_from(row.get::<_, i64>(column)?).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(column, Type::Integer, Box::new(error))
    })
}

pub(super) fn encode_count(value: usize) -> CoreResult<i64> {
    i64::try_from(value)
        .map_err(|_| CoreError::Storage("context count exceeds SQLite integer range".into()))
}

pub(super) fn encode_sequence(value: u64) -> CoreResult<i64> {
    i64::try_from(value)
        .map_err(|_| CoreError::Storage("message sequence exceeds SQLite integer range".into()))
}
