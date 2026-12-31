//! Bounded transport for captured read-only source revisions (no filesystem paths).
use eska_project_core::project::metadata_workspace::{
    MAX_COMMON_SPREADSHEET_BYTES, compare_spreadsheets, visual_compare_spreadsheets,
};
use serde::{Deserialize, Serialize};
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
pub fn spreadsheet_compare() -> ExitCode {
    let mut input = io::stdin().lock().take(MAX_REQUEST);
    let result = serde_json::from_reader::<_, Request>(&mut input)
        .ok()
        .filter(|_| input.limit() > 0)
        .and_then(|request| compare_request(&request));
    if let Some(bytes) = result
        && io::stdout().lock().write_all(&bytes).is_ok()
    {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
