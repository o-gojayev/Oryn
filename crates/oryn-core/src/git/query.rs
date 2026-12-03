#[derive(serde::Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GitBlameLine {
    pub line_num: u32,
    pub commit_hash: String,
    pub commit_short: String,
    pub author: String,
    pub author_mail: String,
    pub author_time: i64,
    pub summary: String,
    pub content: String,
}

pub fn parse_git_blame_porcelain(raw: &str) -> Vec<GitBlameLine> {
    let mut result = Vec::new();
    let mut current_hash = String::new();
    let mut current_line_num: u32 = 0;
    let mut current_author = String::new();
    let mut current_author_mail = String::new();
    let mut current_author_time: i64 = 0;
    let mut current_summary = String::new();

    for line in raw.lines() {
        if let Some(content) = line.strip_prefix('\t') {
            let short = if current_hash.len() >= 8 {
                current_hash[..8].to_string()
            } else {
                current_hash.clone()
            };
            result.push(GitBlameLine {
                line_num: current_line_num,
                commit_hash: current_hash.clone(),
                commit_short: short,
                author: current_author.clone(),
                author_mail: current_author_mail.clone(),
                author_time: current_author_time,
                summary: current_summary.clone(),
                content: content.to_string(),
            });
        } else if let Some(author) = line.strip_prefix("author ") {
            current_author = author.to_string();
        } else if let Some(mail) = line.strip_prefix("author-mail ") {
            current_author_mail = mail.trim_matches(|c| c == '<' || c == '>').to_string();
        } else if let Some(time_str) = line.strip_prefix("author-time ") {
            current_author_time = time_str.trim().parse::<i64>().unwrap_or(0);
        } else if let Some(summary) = line.strip_prefix("summary ") {
            current_summary = summary.to_string();
        } else {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 3
                && parts[0].len() == 40
                && parts[0].chars().all(|c| c.is_ascii_hexdigit())
            {
                current_hash = parts[0].to_string();
                if let Ok(ln) = parts[2].parse::<u32>() {
                    current_line_num = ln;
                }
            }
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_line_porcelain_blame() {
        let sample = "\
deadbeefcafebabe0123456789abcdef01234567 1 1 2
author Alice Smith
author-mail <alice@example.com>
author-time 1700000000
author-tz +0000
committer Alice Smith
committer-mail <alice@example.com>
committer-time 1700000000
committer-tz +0000
summary Initial commit
filename test.txt
\thello world
deadbeefcafebabe0123456789abcdef01234567 2 2
author Alice Smith
author-mail <alice@example.com>
author-time 1700000000
author-tz +0000
committer Alice Smith
committer-mail <alice@example.com>
committer-time 1700000000
committer-tz +0000
summary Initial commit
filename test.txt
\tsecond line";

        let lines = parse_git_blame_porcelain(sample);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].line_num, 1);
        assert_eq!(lines[0].commit_short, "deadbeef");
        assert_eq!(lines[0].author, "Alice Smith");
        assert_eq!(lines[0].author_mail, "alice@example.com");
        assert_eq!(lines[0].author_time, 1700000000);
        assert_eq!(lines[0].summary, "Initial commit");
        assert_eq!(lines[0].content, "hello world");

        assert_eq!(lines[1].line_num, 2);
        assert_eq!(lines[1].content, "second line");
    }
}
