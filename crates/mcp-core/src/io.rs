use tokio::io::AsyncBufReadExt;

/// Reads one `\n`-terminated line, failing with `InvalidData` if it exceeds `max_bytes`.
pub async fn read_bounded_line<R: AsyncBufReadExt + Unpin>(
    reader: &mut R,
    max_bytes: usize,
) -> std::io::Result<Option<String>> {
    let mut buf = Vec::new();
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            break;
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let take_len = pos + 1;
            if buf.len() + take_len > max_bytes {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("Line length exceeds limit of {} bytes", max_bytes),
                ));
            }
            buf.extend_from_slice(&available[..take_len]);
            reader.consume(take_len);
            break;
        } else {
            if buf.len() + available.len() > max_bytes {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("Line length exceeds limit of {} bytes", max_bytes),
                ));
            }
            buf.extend_from_slice(available);
            let len = available.len();
            reader.consume(len);
        }
    }
    if buf.ends_with(b"\n") {
        buf.pop();
        if buf.ends_with(b"\r") {
            buf.pop();
        }
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}
