use std::{
    cell::RefCell,
    io::{BufReader, BufWriter, Read, Write},
    path::Path,
    rc::Rc,
    sync::Arc,
};

use lol_html::{
    HtmlRewriter, MemorySettings, Settings, doc_comments, doc_text, doctype, element, end_tag,
};

use super::cache::TemporaryFile;

const IO_CHUNK_SIZE: usize = 64 * 1024;
const MAX_DATA_URL_CHARS: usize = 256;
const MAX_HTML_PARSER_MEMORY: usize = 256 * 1024 * 1024;

pub(super) async fn sanitize_html_file(
    source: &Path,
    directory: &Path,
) -> Result<Arc<TemporaryFile>, String> {
    let output = TemporaryFile::create(directory, "sanitized").await?;
    let task_output = output.clone();
    let source = source.to_owned();
    let task_output_path = task_output.path().to_owned();
    tokio::task::spawn_blocking(move || sanitize_html_blocking(&source, &task_output_path))
        .await
        .map_err(|error| format!("HTML 清理任务失败：{error}"))??;
    Ok(output)
}

fn sanitize_html_blocking(source: &Path, output: &Path) -> Result<(), String> {
    let source = std::fs::File::open(source)
        .map_err(|error| format!("打开 HTML 文件{}失败：{error}", source.display()))?;
    let mut reader = BufReader::new(source);
    let output_file = std::fs::OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(output)
        .map_err(|error| format!("创建清理后的 HTML 文件{}失败：{error}", output.display()))?;
    let mut writer = BufWriter::new(output_file);
    let sink_error = Rc::new(RefCell::new(None));
    let sink_error_in_callback = sink_error.clone();
    let mut rewriter = Some(HtmlRewriter::new(html_settings(), |chunk: &[u8]| {
        let mut sink_error = sink_error_in_callback.borrow_mut();
        if sink_error.is_none()
            && let Err(error) = writer.write_all(chunk)
        {
            *sink_error = Some(error);
        }
    }));

    let rewrite_result = (|| {
        let mut buffer = vec![0; IO_CHUNK_SIZE];
        loop {
            let read = reader
                .read(&mut buffer)
                .map_err(|error| format!("读取 HTML 失败：{error}"))?;
            if read == 0 {
                break;
            }
            rewriter
                .as_mut()
                .expect("the HTML rewriter must exist until completion")
                .write(&buffer[..read])
                .map_err(|error| format!("清理 HTML 失败：{error}"))?;
            let error = sink_error.borrow_mut().take();
            if let Some(error) = error {
                return Err(format!("写入清理后的 HTML 失败：{error}"));
            }
        }
        rewriter
            .take()
            .expect("the HTML rewriter must exist until completion")
            .end()
            .map_err(|error| format!("完成 HTML 清理失败：{error}"))?;
        Ok::<(), String>(())
    })();
    drop(rewriter);
    rewrite_result?;
    let error = sink_error.borrow_mut().take();
    if let Some(error) = error {
        return Err(format!("写入清理后的 HTML 失败：{error}"));
    }
    writer
        .flush()
        .map_err(|error| format!("刷新清理后的 HTML 文件失败：{error}"))?;
    Ok(())
}

#[derive(Default)]
struct WhitespaceState {
    preformatted_depth: usize,
    suppressed_depth: usize,
    consecutive_newlines: usize,
}

fn html_settings() -> Settings<'static, 'static> {
    let whitespace = Rc::new(RefCell::new(WhitespaceState::default()));
    let whitespace_for_elements = whitespace.clone();
    let whitespace_for_removed = whitespace.clone();
    Settings::new()
        .with_memory_settings(
            MemorySettings::new().with_max_allowed_memory_usage(MAX_HTML_PARSER_MEMORY),
        )
        .append_document_content_handler(doctype!(|doctype| {
            doctype.remove();
            Ok(())
        }))
        .append_document_content_handler(doc_comments!(|comment| {
            comment.remove();
            Ok(())
        }))
        .append_document_content_handler(doc_text!(move |text| {
            let mut state = whitespace.borrow_mut();
            if state.suppressed_depth > 0 {
                return Ok(());
            }
            if state.preformatted_depth == 0 {
                let normalized = normalize_html_whitespace(text.as_str(), &mut state);
                text.set_str(normalized);
            }
            Ok(())
        }))
        .append_element_content_handler(element!("pre, textarea", move |element| {
            {
                let mut state = whitespace_for_elements.borrow_mut();
                state.preformatted_depth += 1;
                state.consecutive_newlines = 0;
            }
            let whitespace_for_end = whitespace_for_elements.clone();
            element.on_end_tag(end_tag!(move |_end| {
                let mut state = whitespace_for_end.borrow_mut();
                state.preformatted_depth = state.preformatted_depth.saturating_sub(1);
                state.consecutive_newlines = 0;
                Ok(())
            }))?;
            Ok(())
        }))
        .append_element_content_handler(element!(
            "head, script, style, noscript, iframe, object, template",
            move |element| {
                whitespace_for_removed.borrow_mut().suppressed_depth += 1;
                element.remove();
                let whitespace_for_end = whitespace_for_removed.clone();
                element.on_end_tag(end_tag!(move |_end| {
                    let mut state = whitespace_for_end.borrow_mut();
                    state.suppressed_depth = state.suppressed_depth.saturating_sub(1);
                    Ok(())
                }))?;
                Ok(())
            }
        ))
        .append_element_content_handler(element!("meta, link, base, embed", |element| {
            element.remove();
            Ok(())
        }))
        .append_element_content_handler(element!("html, body", |element| {
            element.remove_and_keep_content();
            Ok(())
        }))
        .append_element_content_handler(element!("*", |element| {
            let attributes = element
                .attributes()
                .iter()
                .map(|attribute| (attribute.name(), attribute.value()))
                .collect::<Vec<_>>();
            for (name, value) in attributes {
                if should_remove_attribute(&name, &value) {
                    element.remove_attribute(&name);
                }
            }
            Ok(())
        }))
}

fn normalize_html_whitespace(input: &str, state: &mut WhitespaceState) -> String {
    let mut output = String::with_capacity(input.len());
    let mut characters = input.chars().peekable();
    while let Some(character) = characters.next() {
        match character {
            '\r' | '\n' => {
                if character == '\r' && characters.peek() == Some(&'\n') {
                    characters.next();
                }
                if state.consecutive_newlines < 2 {
                    output.push('\n');
                }
                state.consecutive_newlines = state.consecutive_newlines.saturating_add(1);
            }
            _ if character.is_whitespace() => {
                // 空行中的缩进没有意义；普通行内空白则保留。
                if state.consecutive_newlines == 0 {
                    output.push(character);
                }
            }
            _ => {
                state.consecutive_newlines = 0;
                output.push(character);
            }
        }
    }
    output
}

fn should_remove_attribute(name: &str, value: &str) -> bool {
    let name = name.to_ascii_lowercase();
    if matches!(
        name.as_str(),
        "id" | "class" | "style" | "srcdoc" | "srcset"
    ) || name.starts_with("on")
    {
        return true;
    }
    if !matches!(
        name.as_str(),
        "href"
            | "xlink:href"
            | "src"
            | "action"
            | "formaction"
            | "poster"
            | "data"
            | "background"
            | "ping"
    ) {
        return false;
    }

    let normalized = normalize_url(value);
    normalized.starts_with("javascript:")
        || normalized.starts_with("vbscript:")
        || (name == "ping"
            && (normalized.contains("javascript:") || normalized.contains("vbscript:")))
        || (normalized.starts_with("data:")
            && normalized.contains(";base64,")
            && value.len() > MAX_DATA_URL_CHARS)
}

fn normalize_url(value: &str) -> String {
    decode_url_entities(value)
        .chars()
        .filter(|character| {
            !character.is_whitespace() && !character.is_ascii_control() && *character != '\0'
        })
        .flat_map(char::to_lowercase)
        .collect()
}

/// URL 属性中的字符引用会先被浏览器解码；只解码可能影响 scheme 判断的引用即可。
fn decode_url_entities(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut rest = value;
    while let Some(start) = rest.find('&') {
        output.push_str(&rest[..start]);
        let candidate = &rest[start..];

        let (radix, prefix_length) = if candidate.starts_with("&#x") || candidate.starts_with("&#X")
        {
            (16, 3)
        } else if candidate.starts_with("&#") {
            (10, 2)
        } else {
            (0, 0)
        };
        if radix != 0 {
            let tail = &candidate[prefix_length..];
            let digit_count = tail
                .bytes()
                .take_while(|byte| {
                    if radix == 16 {
                        byte.is_ascii_hexdigit()
                    } else {
                        byte.is_ascii_digit()
                    }
                })
                .count();
            if digit_count > 0 {
                let decoded = u32::from_str_radix(&tail[..digit_count], radix)
                    .ok()
                    .and_then(char::from_u32);
                if let Some(character) = decoded {
                    output.push(character);
                    let mut consumed = prefix_length + digit_count;
                    if candidate[consumed..].starts_with(';') {
                        consumed += 1;
                    }
                    rest = &candidate[consumed..];
                    continue;
                }
            }
        }

        let Some(end) = candidate.find(';').filter(|end| *end <= 16) else {
            output.push('&');
            rest = &candidate[1..];
            continue;
        };
        let decoded = match candidate[1..end].to_ascii_lowercase().as_str() {
            "colon" => Some(':'),
            "tab" => Some('\t'),
            "newline" => Some('\n'),
            _ => None,
        };
        if let Some(character) = decoded {
            output.push(character);
            rest = &candidate[end + 1..];
        } else {
            output.push('&');
            rest = &candidate[1..];
        }
    }
    output.push_str(rest);
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sanitize(html: &str) -> String {
        let mut output = Vec::new();
        let mut rewriter = HtmlRewriter::new(html_settings(), |chunk: &[u8]| {
            output.extend_from_slice(chunk);
        });
        // 故意分块，覆盖跨 token 的流式处理。
        for chunk in html.as_bytes().chunks(7) {
            rewriter.write(chunk).unwrap();
        }
        rewriter.end().unwrap();
        String::from_utf8(output).unwrap()
    }

    #[test]
    fn keeps_body_structure_and_safe_links_but_removes_active_content() {
        let base64 = format!("data:image/png;base64,{}", "A".repeat(300));
        let html = format!(
            r#"<!doctype html><html><head><title>标题</title><style>bad()</style></head><body><!--注释--><main id="main" class="wide" onclick="bad()" style="color:red"><h1>标题</h1><script>bad()</script><a id="bad" href="java&#x09;script:alert(1)">坏链接</a><a href="/docs" title="安全">安全链接</a><img src="{base64}" alt="图片"><p data-value="保留">正文</p></main></body></html>"#
        );
        let output = sanitize(&html);
        assert!(!output.contains("<html"));
        assert!(!output.contains("<body"));
        assert!(!output.contains("<head"));
        assert!(!output.contains("script"));
        assert!(!output.contains("style"));
        assert!(!output.contains("注释"));
        assert!(!output.contains("id="));
        assert!(!output.contains("class="));
        assert!(!output.contains("onclick"));
        assert!(!output.contains("base64"));
        assert!(output.contains(r#"<a href="/docs" title="安全">安全链接</a>"#));
        assert!(output.contains(r#"<p data-value="保留">正文</p>"#));
        assert!(output.contains("<h1>标题</h1>"));
    }

    #[test]
    fn removes_javascript_scheme_despite_case_whitespace_and_entities() {
        for href in [
            "javascript:alert(1)",
            " JAVA\tSCRIPT:alert(1)",
            "java&#115;cript&colon;alert(1)",
            "javascript&#58alert(1)",
            "vbscript:bad()",
        ] {
            let output = sanitize(&format!(r#"<a href="{href}">链接</a>"#));
            assert_eq!(output, "<a>链接</a>", "href: {href}");
        }

        let output = sanitize(
            r#"<svg><a xlink:href="javascript&#58alert(1)">矢量链接</a></svg><a ping="https://safe.example javascript:bad()">文本</a>"#,
        );
        assert!(!output.contains("xlink:href"));
        assert!(!output.contains("ping="));
    }

    #[test]
    fn collapses_blank_lines_outside_preformatted_content() {
        let output = sanitize(
            "<html><head><title>标题</title></head><body>\n  <header>页眉</header>\n  <script>bad()</script>\n\n\n  <main>\n    <p>第一段</p>\n\n\n    <p>第二段</p>\n    <span>甲</span> <span>乙</span>\n  </main>\n</body></html>",
        );
        assert!(!output.contains("\n\n\n"), "{output}");
        assert!(output.contains("</span> <span>"), "{output}");

        let output = sanitize("<pre>第一行\n\n\n第三行  </pre><textarea>甲\n\n\n乙</textarea>");
        assert!(output.contains("<pre>第一行\n\n\n第三行  </pre>"));
        assert!(output.contains("<textarea>甲\n\n\n乙</textarea>"));
    }
}
