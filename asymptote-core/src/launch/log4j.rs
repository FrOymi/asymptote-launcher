//! Превращает XML-вывод игры в обычные строки лога.
//!
//! Конфиг log4j, который Mojang присылает вместе с версией, заставляет игру (1.7 и новее) печатать события так:
//!
//! ```text
//! <log4j:Event logger="..." timestamp="1700000000000" level="INFO" thread="Render thread">
//!   <log4j:Message><![CDATA[Setting user: Steve]]></log4j:Message>
//!   <log4j:Throwable><![CDATA[java.lang...]]></log4j:Throwable>
//! </log4j:Event>
//! ```
//!
//! Показывать такое игроку нельзя, поэтому собираем событие целиком и отдаём `[INFO] [Render thread] Setting user: Steve`.
//! Строки вне событий (старые версии, вывод модов, падение JVM) проходят без изменений.

/// Событие без закрывающего тега длиннее этого считаем испорченным и отдаём как есть.
const MAX_EVENT_BYTES: usize = 256 * 1024;

#[derive(Default)]
pub(super) struct Log4jDecoder {
    buffer: String,
}

impl Log4jDecoder {
    /// Принимает очередную строку вывода, возвращает готовые строки для показа (их может не быть).
    pub fn push(&mut self, line: &str) -> Vec<String> {
        if self.buffer.is_empty() && !line.trim_start().starts_with("<log4j:Event") {
            return vec![line.to_string()];
        }
        if !self.buffer.is_empty() {
            self.buffer.push('\n');
        }
        self.buffer.push_str(line);

        if line.trim_end().ends_with("</log4j:Event>") {
            let event = std::mem::take(&mut self.buffer);
            return render(&event).unwrap_or_else(|| lines(&event));
        }
        if self.buffer.len() > MAX_EVENT_BYTES {
            return self.finish();
        }
        Vec::new()
    }

    /// Отдаёт то, что осталось в буфере, когда вывод закончился.
    pub fn finish(&mut self) -> Vec<String> {
        lines(&std::mem::take(&mut self.buffer))
    }
}

fn lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_string).collect()
}

fn render(event: &str) -> Option<Vec<String>> {
    let head = &event[..event.find('>')?];
    let level = attribute(head, "level").unwrap_or("INFO");
    let thread = attribute(head, "thread").unwrap_or("main");
    let message = element(event, "log4j:Message")?;

    let mut out: Vec<String> = Vec::new();
    for (i, line) in message.lines().enumerate() {
        out.push(if i == 0 { format!("[{level}] [{thread}] {line}") } else { line.to_string() });
    }
    if let Some(stack) = element(event, "log4j:Throwable") {
        out.extend(lines(stack.trim_end()));
    }
    Some(out)
}

fn attribute<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    let marker = format!(" {name}=\"");
    let start = head.find(&marker)? + marker.len();
    let rest = &head[start..];
    Some(&rest[..rest.find('"')?])
}

/// Текст элемента: внутри `CDATA` берём как есть (в нём `]]>` записан как `]]>]]&gt;<![CDATA[`).
fn element(event: &str, tag: &str) -> Option<String> {
    let start = event.find(&format!("<{tag}>"))? + tag.len() + 2;
    let end = event.rfind(&format!("</{tag}>"))?;
    let body = event.get(start..end)?.trim();
    let body = body.strip_prefix("<![CDATA[").and_then(|b| b.strip_suffix("]]>")).unwrap_or(body);
    Some(body.replace("]]>]]&gt;<![CDATA[", "]]>"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn feed(text: &str) -> Vec<String> {
        let mut decoder = Log4jDecoder::default();
        let mut out: Vec<String> = text.lines().flat_map(|l| decoder.push(l)).collect();
        out.extend(decoder.finish());
        out
    }

    #[test]
    fn events_become_readable_lines_and_plain_lines_pass_through() {
        let text = "plain line\n<log4j:Event logger=\"a.B\" timestamp=\"1\" level=\"INFO\" thread=\"Render thread\">\n  <log4j:Message><![CDATA[Setting user: Steve]]></log4j:Message>\n</log4j:Event>\nafter";
        assert_eq!(feed(text), ["plain line", "[INFO] [Render thread] Setting user: Steve", "after"]);
    }

    #[test]
    fn stack_traces_are_kept() {
        let text = "<log4j:Event logger=\"a\" timestamp=\"1\" level=\"ERROR\" thread=\"main\">\n  <log4j:Message><![CDATA[Boom]]></log4j:Message>\n  <log4j:Throwable><![CDATA[java.lang.Error: x\n\tat a.B.c(B.java:1)\n]]></log4j:Throwable>\n</log4j:Event>";
        assert_eq!(feed(text), ["[ERROR] [main] Boom", "java.lang.Error: x", "\tat a.B.c(B.java:1)"]);
    }

    #[test]
    fn unfinished_event_is_not_lost() {
        assert_eq!(feed("<log4j:Event level=\"INFO\">\n  <log4j:Message>x").len(), 2);
    }
}
