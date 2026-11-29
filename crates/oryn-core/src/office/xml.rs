use std::fs::File;
use std::io::Read;

pub const MAX_ENTRY_BYTES: u64 = 12 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub enum Node<'a> {
    Open(&'a str, &'a str),
    Close(&'a str),
    Empty(&'a str, &'a str),
    Text(&'a str),
}

pub fn scan(xml: &str) -> Vec<Node<'_>> {
    let bytes = xml.as_bytes();
    let mut out = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] != b'<' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'<' {
                i += 1;
            }
            out.push(Node::Text(&xml[start..i]));
            continue;
        }

        if xml[i..].starts_with("<!--") {
            i = find_from(xml, i, "-->").map_or(bytes.len(), |p| p + 3);
            continue;
        }
        if xml[i..].starts_with("<![CDATA[") {
            let start = i + 9;
            let end = find_from(xml, start, "]]>").unwrap_or(bytes.len());
            out.push(Node::Text(&xml[start..end.min(bytes.len())]));
            i = (end + 3).min(bytes.len());
            continue;
        }
        if xml[i..].starts_with("<?") || xml[i..].starts_with("<!") {
            i = find_from(xml, i, ">").map_or(bytes.len(), |p| p + 1);
            continue;
        }

        let mut j = i + 1;
        let mut quote = 0u8;
        while j < bytes.len() {
            let c = bytes[j];
            if quote != 0 {
                if c == quote {
                    quote = 0;
                }
            } else if c == b'"' || c == b'\'' {
                quote = c;
            } else if c == b'>' {
                break;
            }
            j += 1;
        }
        if j >= bytes.len() {
            break;
        }

        let inner = &xml[i + 1..j];
        i = j + 1;

        if let Some(name) = inner.strip_prefix('/') {
            out.push(Node::Close(name.trim()));
        } else if let Some(body) = inner.strip_suffix('/') {
            let (name, attrs) = split_name(body);
            out.push(Node::Empty(name, attrs));
        } else {
            let (name, attrs) = split_name(inner);
            out.push(Node::Open(name, attrs));
        }
    }

    out
}

fn find_from(hay: &str, from: usize, needle: &str) -> Option<usize> {
    hay.get(from..)
        .and_then(|s| s.find(needle))
        .map(|p| p + from)
}

fn split_name(inner: &str) -> (&str, &str) {
    let trimmed = inner.trim_start();
    match trimmed.find(|c: char| c.is_whitespace()) {
        Some(p) => (&trimmed[..p], trimmed[p..].trim()),
        None => (trimmed, ""),
    }
}

pub fn attr<'a>(attrs: &'a str, key: &str) -> Option<&'a str> {
    let mut rest = attrs;
    while let Some(eq) = rest.find('=') {
        let name = rest[..eq].trim().trim_start_matches('/');
        let after = rest[eq + 1..].trim_start();
        let quote = after.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let value_start = quote.len_utf8();
        let end = after[value_start..].find(quote)? + value_start;
        if name == key {
            return Some(&after[value_start..end]);
        }
        rest = &after[end + quote.len_utf8()..];
    }
    None
}

pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let tail = &rest[amp..];
        let semi = match tail.find(';') {
            Some(p) if (1..=12).contains(&p) => p,
            _ => {
                out.push('&');
                rest = &tail[1..];
                continue;
            }
        };
        let body = &tail[1..semi];
        let replacement = match body {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => body
                .strip_prefix('#')
                .and_then(|n| match n.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => n.parse::<u32>().ok(),
                })
                .and_then(char::from_u32),
        };
        match replacement {
            Some(c) => out.push(c),
            None => out.push_str(&tail[..=semi]),
        }
        rest = &tail[semi + 1..];
    }
    out.push_str(rest);
    out
}

pub fn read_entry(zip: &mut zip::ZipArchive<File>, name: &str) -> Option<String> {
    let mut entry = zip.by_name(name).ok()?;
    if entry.size() > MAX_ENTRY_BYTES {
        return None;
    }
    let mut buf = String::new();
    entry.read_to_string(&mut buf).ok()?;
    Some(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_splits_tags_from_text() {
        let nodes = scan("<a x=\"1\">hi</a><b/>");
        assert_eq!(nodes[0], Node::Open("a", "x=\"1\""));
        assert_eq!(nodes[1], Node::Text("hi"));
        assert_eq!(nodes[2], Node::Close("a"));
        assert_eq!(nodes[3], Node::Empty("b", ""));
    }

    #[test]
    fn scan_ignores_a_gt_inside_an_attribute_value() {
        let nodes = scan("<a t=\"x>y\">z</a>");
        assert_eq!(nodes[0], Node::Open("a", "t=\"x>y\""));
        assert_eq!(nodes[1], Node::Text("z"));
    }

    #[test]
    fn scan_skips_comments_and_declarations_but_keeps_cdata() {
        let nodes = scan("<?xml version=\"1.0\"?><!-- note --><a><![CDATA[raw<>]]></a>");
        assert_eq!(nodes[0], Node::Open("a", ""));
        assert_eq!(nodes[1], Node::Text("raw<>"));
    }

    #[test]
    fn attr_reads_values_and_ignores_prefixes_of_other_keys() {
        assert_eq!(attr("r=\"A1\" t=\"s\"", "t"), Some("s"));
        assert_eq!(attr("rid=\"9\" r=\"A1\"", "r"), Some("A1"));
        assert_eq!(attr("r='B2'", "r"), Some("B2"));
        assert_eq!(attr("r=\"A1\"", "missing"), None);
    }

    #[test]
    fn decode_entities_handles_named_and_numeric_forms() {
        assert_eq!(decode_entities("a &amp; b"), "a & b");
        assert_eq!(decode_entities("&lt;tag&gt;"), "<tag>");
        assert_eq!(decode_entities("&quot;q&apos;"), "\"q'");
        assert_eq!(decode_entities("&#65;&#x42;"), "AB");
        assert_eq!(decode_entities("Tom & Jerry"), "Tom & Jerry");
        assert_eq!(decode_entities("&unknown;"), "&unknown;");
    }

    #[test]
    fn unfinished_tags_and_unquoted_values_are_ignored() {
        assert_eq!(
            scan("<a>x</a><b"),
            vec![Node::Open("a", ""), Node::Text("x"), Node::Close("a")]
        );
        assert_eq!(attr("a=b", "a"), None);
    }

    #[test]
    fn oversized_parts_are_not_read() {
        use std::io::Write;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.zip");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        zip.start_file("big.xml", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&vec![b' '; MAX_ENTRY_BYTES as usize + 1])
            .unwrap();
        zip.finish().unwrap();
        let mut zip = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
        assert!(read_entry(&mut zip, "big.xml").is_none());
        assert!(read_entry(&mut zip, "gone.xml").is_none());
    }
}
