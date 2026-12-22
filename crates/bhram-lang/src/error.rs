use std::fmt;

/// Line and column, both from 1. Columns count characters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Pos {
    pub line: u32,
    pub col: u32,
}

/// What is wrong, where, and what to try.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub pos: Pos,
    pub message: String,
    pub help: Option<String>,
}
pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub fn new(pos: Pos, message: impl Into<String>) -> Self {
        Self {
            pos,
            message: message.into(),
            help: None,
        }
    }
    /// The same, unless something more to the point was said already.
    pub(crate) fn or_help(self, help: impl Into<String>) -> Self {
        match self.help {
            Some(_) => self,
            None => self.help(help),
        }
    }
    pub fn help(mut self, h: impl Into<String>) -> Self {
        self.help = Some(h.into());
        self
    }
    /// With the line of the source and a mark under the place.
    pub fn show(&self, source: &str) -> String {
        let mut s = format!(
            "error at {}:{}: {}\n",
            self.pos.line, self.pos.col, self.message
        );
        let line = usize::try_from(self.pos.line)
            .unwrap_or(1)
            .saturating_sub(1);
        if let Some(text) = source.lines().nth(line) {
            let n = format!("{:>4} | ", self.pos.line);
            let gap: String = text
                .chars()
                .take(usize::try_from(self.pos.col).unwrap_or(1).saturating_sub(1))
                .map(|c| if c == '\t' { '\t' } else { ' ' })
                .collect();
            let margin = " ".repeat(n.len());
            s.push_str(&format!("{n}{text}\n{margin}{gap}^\n"));
        }
        if let Some(h) = &self.help {
            s.push_str(&format!("  help: {h}\n"));
        }
        s
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.pos.line, self.pos.col, self.message)?;
        if let Some(h) = &self.help {
            write!(f, " ({h})")?;
        }
        Ok(())
    }
}
impl std::error::Error for Error {}

/// The known name closest to `name`, if it is close enough to be a typo.
pub(crate) fn closest<'a>(name: &str, known: impl Iterator<Item = &'a str>) -> Option<&'a str> {
    let a: Vec<char> = name.chars().take(64).collect();
    known
        .map(|k| (distance(&a, &k.chars().take(64).collect::<Vec<_>>()), k))
        .filter(|(d, k)| *d <= 1 + k.len() / 4 && *d < k.len())
        .min()
        .map(|(_, k)| k)
}
fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut next = vec![i + 1];
        let mut left = i + 1;
        for ((y, up_left), up) in b.iter().zip(&row).zip(row.iter().skip(1)) {
            let same = x.to_ascii_lowercase() == y.to_ascii_lowercase();
            left = (left + 1).min(up + 1).min(up_left + usize::from(!same));
            next.push(left);
        }
        row = next;
    }
    row.last().copied().unwrap_or(0)
}
