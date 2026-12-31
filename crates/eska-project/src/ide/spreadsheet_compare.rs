//! Bounded transport for captured read-only source revisions (no filesystem paths).
use eska_project_core::project::metadata_workspace::{
    MAX_COMMON_SPREADSHEET_BYTES, captured_spreadsheet_pictures, compare_spreadsheets,
    visual_compare_spreadsheets,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    io::{self, Read, Write},
    process::ExitCode,
};

const MAX_REPLY: usize = 32 * 1024 * 1024;
const MAX_REQUEST: u64 = (MAX_COMMON_SPREADSHEET_BYTES as u64) * 12 + 4096;
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request {
    before: Option<String>,
    after: Option<String>,
    #[serde(default)]
    include_layouts: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct PictureRequest {
    source: String,
    snapshot: String,
    indices: Vec<u32>,
}

struct BoundedReply(Vec<u8>);
impl Write for BoundedReply {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        if data.len() > MAX_REPLY - self.0.len() {
            return Err(io::Error::other("spreadsheet comparison too large"));
        }
        self.0.extend_from_slice(data);
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn serialize(value: &impl Serialize) -> Option<Vec<u8>> {
    let mut reply = BoundedReply(Vec::new());
    serde_json::to_writer(&mut reply, value).ok()?;
    Some(reply.0)
}
fn compare_request(request: &Request) -> Option<Vec<u8>> {
    let before = request.before.as_deref().map(str::as_bytes);
    let after = request.after.as_deref().map(str::as_bytes);
    if request.include_layouts {
        serialize(&visual_compare_spreadsheets(before, after).ok()?)
    } else {
        serialize(&compare_spreadsheets(before, after).ok()?)
    }
}
fn capture<T: DeserializeOwned>(
    limit: u64,
    handle: impl FnOnce(&T) -> Option<Vec<u8>>,
) -> ExitCode {
    let mut input = io::stdin().lock().take(limit);
    let result = serde_json::from_reader::<_, T>(&mut input)
        .ok()
        .filter(|_| input.limit() > 0)
        .and_then(|request| handle(&request));
    if let Some(bytes) = result
        && io::stdout().lock().write_all(&bytes).is_ok()
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

pub fn spreadsheet_compare() -> ExitCode {
    capture(MAX_REQUEST, compare_request)
}
pub fn spreadsheet_captured_pictures() -> ExitCode {
    capture(MAX_REQUEST / 2 + 4096, |request: &PictureRequest| {
        serialize(
            &captured_spreadsheet_pictures(
                request.source.as_bytes(),
                &request.snapshot,
                &request.indices,
            )
            .ok()?,
        )
    })
}
