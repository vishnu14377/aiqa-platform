//! The Python exception types aiqa raises or catches, with the text `str(e)` gives for each.

use std::fmt;
use std::path::Path;

#[derive(Debug, Clone)]
pub enum Error {
    /// `ConfigError`
    Config(String),
    /// `DatasetError`
    Dataset(String),
    /// `AuthError`
    Auth(String),
    /// `FileNotFoundError` (the full `[Errno 2] ...` text)
    FileNotFound(String),
    /// `ValueError` and its subclasses (`json.JSONDecodeError`)
    Value(String),
    /// `http.HttpError`
    Http {
        msg: String,
        status: Option<u16>,
        body: String,
    },
    /// `llm.LLMError`
    Llm(String),
    /// `cost.BudgetExceeded`
    Budget(String),
    /// `SystemExit("message")`: printed to stderr, exit code 1
    Exit(String),
    /// `KeyError(key)`: `str(e)` is the key's repr
    Key(String),
    /// `TypeError`
    Type(String),
    /// Any other exception the original lets escape: `(type name, message)`
    Other(String, String),
}

impl Error {
    /// The exception's class name, as `type(e).__name__` gives it.
    pub fn type_name(&self) -> &str {
        match self {
            Error::Config(_) => "ConfigError",
            Error::Dataset(_) => "DatasetError",
            Error::Auth(_) => "AuthError",
            Error::FileNotFound(_) => "FileNotFoundError",
            Error::Value(_) => "ValueError",
            Error::Http { .. } => "HttpError",
            Error::Llm(_) => "LLMError",
            Error::Budget(_) => "BudgetExceeded",
            Error::Exit(_) => "SystemExit",
            Error::Key(_) => "KeyError",
            Error::Type(_) => "TypeError",
            Error::Other(t, _) => t,
        }
    }

    pub fn http_status(&self) -> Option<u16> {
        match self {
            Error::Http { status, .. } => *status,
            _ => None,
        }
    }

    /// `KeyError('x')`.
    pub fn key(k: &str) -> Error {
        Error::Key(crate::py::str_repr(k))
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Config(m)
            | Error::Dataset(m)
            | Error::Auth(m)
            | Error::FileNotFound(m)
            | Error::Value(m)
            | Error::Llm(m)
            | Error::Budget(m)
            | Error::Exit(m)
            | Error::Key(m)
            | Error::Type(m) => f.write_str(m),
            Error::Http { msg, .. } => f.write_str(msg),
            Error::Other(_, m) => f.write_str(m),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

/// `Path.read_text()`, with Python's error for a missing file or a folder.
pub fn read_text(p: &Path) -> Result<String> {
    match std::fs::read(p) {
        Ok(bytes) => String::from_utf8(bytes).map_err(|e| {
            let pos = e.utf8_error().valid_up_to();
            let byte = e.as_bytes()[pos];
            Error::Value(format!(
                "'utf-8' codec can't decode byte 0x{byte:02x} in position {pos}: invalid start byte"
            ))
        }),
        Err(e) => Err(io_error(&e, p)),
    }
}

/// `Path.read_text(errors="ignore")`.
pub fn read_text_lossy(p: &Path) -> Result<String> {
    match std::fs::read(p) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).replace('\u{fffd}', "")),
        Err(e) => Err(io_error(&e, p)),
    }
}

/// An `OSError` as Python words it: `[Errno 2] No such file or directory: 'path'`.
pub fn io_error(e: &std::io::Error, p: &Path) -> Error {
    let shown = crate::py::str_repr(&p.to_string_lossy());
    match e.kind() {
        std::io::ErrorKind::NotFound => {
            Error::FileNotFound(format!("[Errno 2] No such file or directory: {shown}"))
        }
        std::io::ErrorKind::IsADirectory => Error::Other(
            "IsADirectoryError".into(),
            format!("[Errno 21] Is a directory: {shown}"),
        ),
        std::io::ErrorKind::PermissionDenied => Error::Other(
            "PermissionError".into(),
            format!("[Errno 13] Permission denied: {shown}"),
        ),
        std::io::ErrorKind::NotADirectory => Error::Other(
            "NotADirectoryError".into(),
            format!("[Errno 20] Not a directory: {shown}"),
        ),
        _ => Error::Other("OSError".into(), format!("{e}: {shown}")),
    }
}

/// `Path.write_text(text)`.
pub fn write_text(p: &Path, text: &str) -> Result<()> {
    std::fs::write(p, text).map_err(|e| io_error(&e, p))
}

/// Opens a file for appending, as `path.open("a")`.
pub fn append_text(p: &Path, text: &str) -> Result<()> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(p)
        .map_err(|e| io_error(&e, p))?;
    f.write_all(text.as_bytes()).map_err(|e| io_error(&e, p))
}

/// `path.mkdir(parents=True, exist_ok=True)`.
pub fn mkdirs(p: &Path) -> Result<()> {
    std::fs::create_dir_all(p).map_err(|e| io_error(&e, p))
}
