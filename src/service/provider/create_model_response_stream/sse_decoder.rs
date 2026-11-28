//! 可跨字节分块使用的增量式 SSE 解码器。

use std::string::FromUtf8Error;

/// 一个已经完成分发的服务器发送事件（SSE）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    /// `event` 字段指定的事件名；未指定时为 `None`。
    pub event: Option<String>,
    /// 按 SSE 规则用换行连接后的事件数据。
    pub data: String,
}

/// 将任意边界的字节分块增量解码为 SSE 事件。
///
/// 解码器会保留不完整行和尚未遇到空行的事件，因此调用方无需考虑网络分块边界。
#[derive(Debug, Default)]
pub struct SseDecoder {
    /// 尚未形成完整行的原始字节，允许 UTF-8 字符跨分块到达。
    buffer: Vec<u8>,
    /// 当前事件已累计的 `data` 字段，每行末尾暂存一个换行符。
    data: String,
    /// 当前事件最近一次 `event` 字段的值。
    event: Option<String>,
}

impl SseDecoder {
    /// 创建不带有缓冲数据的空解码器；无入参，返回可直接接收字节分块的 `SseDecoder`。
    pub fn new() -> Self {
        Self::default()
    }

    /// 向解码器追加一个字节分块，并返回本次补齐后可以分发的全部事件。
    ///
    /// `chunk` 可以是任意长度的原始字节，甚至只包含半个字符或半个换行符。成功时返回按输入
    /// 顺序排列的事件；完整行包含非法 UTF-8 时返回 `FromUtf8Error`，不完整数据会继续缓冲。
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, FromUtf8Error> {
        self.buffer.extend_from_slice(chunk);
        self.decode_lines(false)
    }

    /// 标记输入结束，解码剩余字节并分发最后一个尚未以空行结束的事件。
    ///
    /// 无入参，调用后消费解码器。成功时返回剩余事件；末尾数据包含非法 UTF-8 时返回
    /// `FromUtf8Error`。
    pub fn finish(mut self) -> Result<Vec<SseEvent>, FromUtf8Error> {
        let mut events = self.decode_lines(true)?;
        if let Some(event) = self.take_event() {
            events.push(event);
        }
        Ok(events)
    }

    /// 解码缓冲区中所有已经完整的行，在 EOF 模式下还将剩余字节视为最后一行。
    ///
    /// `eof` 表示输入是否已经结束。成功时返回本批行触发的事件；任一行不是合法 UTF-8 时
    /// 返回 `FromUtf8Error`。
    fn decode_lines(&mut self, eof: bool) -> Result<Vec<SseEvent>, FromUtf8Error> {
        let mut events = Vec::new();

        while let Some((line_end, separator_len)) = find_line_ending(&self.buffer, eof) {
            let line = self.buffer.drain(..line_end).collect();
            self.buffer.drain(..separator_len);
            self.process_line(&String::from_utf8(line)?, &mut events);
        }

        if eof && !self.buffer.is_empty() {
            let line = String::from_utf8(std::mem::take(&mut self.buffer))?;
            self.process_line(&line, &mut events);
        }

        Ok(events)
    }

    /// 按 SSE 字段规则处理一行，并在空行处把完整事件追加到 `events`。
    ///
    /// `line` 是不含换行符的一行，`events` 是输出事件列表；函数返回 `()`，注释行、未知字段
    /// 以及没有数据的事件不会生成输出。
    fn process_line(&mut self, line: &str, events: &mut Vec<SseEvent>) {
        if line.is_empty() {
            if let Some(event) = self.take_event() {
                events.push(event);
            }
            return;
        }

        if line.starts_with(':') {
            return;
        }

        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line, ""),
        };

        match field {
            "data" => {
                self.data.push_str(value);
                self.data.push('\n');
            }
            "event" => self.event = Some(value.to_string()),
            _ => {}
        }
    }

    /// 取出当前已累积的事件，并重置事件名和数据缓冲。
    ///
    /// 无入参；存在 `data` 字段时返回去除最后一个拼接换行符的 `SseEvent`，否则返回 `None`。
    fn take_event(&mut self) -> Option<SseEvent> {
        let event = self.event.take();
        if self.data.is_empty() {
            return None;
        }

        let mut data = std::mem::take(&mut self.data);
        data.pop();
        Some(SseEvent { event, data })
    }
}

/// 查找缓冲区中第一个 LF、CRLF 或 CR 行结束符。
///
/// `buffer` 是待扫描字节，`eof` 表示是否输入结束。返回 `(line_end, separator_len)`，分别
/// 表示行内容末尾和换行符字节数；没有完整换行符时返回 `None`。非 EOF 时末尾的孤立 CR
/// 必须等待下一分块，以区分它是独立换行还是 CRLF 的前半部分。
fn find_line_ending(buffer: &[u8], eof: bool) -> Option<(usize, usize)> {
    for (index, byte) in buffer.iter().enumerate() {
        match byte {
            b'\n' => return Some((index, 1)),
            b'\r' => {
                if let Some(next) = buffer.get(index + 1) {
                    return Some((index, if *next == b'\n' { 2 } else { 1 }));
                }
                if eof {
                    return Some((index, 1));
                }
                return None;
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 验证任意分块、拆分 CRLF 和 UTF-8 字符都能还原多行事件，并保留事件名、忽略注释。
    ///
    /// 无入参，返回 `()`；解码或事件内容不符合预期时测试失败。
    #[test]
    fn decodes_events_across_arbitrary_chunk_boundaries() {
        let input = b": keepalive\r\nevent: message\r\ndata: first\r\ndata: \xE4\xB8\xAD\r\n\r\ndata: second\n\n";
        let mut decoder = SseDecoder::new();
        let mut events = Vec::new();

        for chunk in input.chunks(3) {
            events.extend(decoder.push(chunk).unwrap());
        }
        events.extend(decoder.finish().unwrap());

        assert_eq!(
            events,
            vec![
                SseEvent {
                    event: Some("message".to_string()),
                    data: "first\n中".to_string(),
                },
                SseEvent {
                    event: None,
                    data: "second".to_string(),
                },
            ]
        );
    }

    /// 验证独立 CR 可以作为换行符，且 EOF 会分发没有空行结尾的最后事件。
    ///
    /// 无入参，返回 `()`；解码或最终事件不符合预期时测试失败。
    #[test]
    fn decodes_bare_cr_and_flushes_final_event_at_eof() {
        let mut decoder = SseDecoder::new();
        assert!(
            decoder
                .push(b"event: final\rdata: done")
                .unwrap()
                .is_empty()
        );
        let events = decoder.finish().unwrap();

        assert_eq!(
            events,
            vec![SseEvent {
                event: Some("final".to_string()),
                data: "done".to_string(),
            }]
        );
    }

    /// 验证完整事件行中的非法 UTF-8 会向调用方报告错误。
    ///
    /// 无入参，返回 `()`；非法输入被意外接受或未返回原始错误字节时测试失败。
    #[test]
    fn rejects_invalid_utf8() {
        let mut decoder = SseDecoder::new();
        let error = decoder.push(b"data: \xFF\n\n").unwrap_err();
        assert!(!error.as_bytes().is_empty());
    }

    /// 验证只有元数据或注释的事件没有数据可分发。
    ///
    /// 无入参，返回 `()`；产生意外事件时测试失败。
    #[test]
    fn ignores_events_without_data() {
        let mut decoder = SseDecoder::new();
        let events = decoder.push(b"event: ignored\n\n: comment\n\n").unwrap();
        assert!(events.is_empty());
    }
}
