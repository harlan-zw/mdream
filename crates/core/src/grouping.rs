//! Group only opted-in containers. Hold source until validation succeeds so
//! that a late invalid child can fall back without rolling back the renderer.
use crate::{HtmlToMarkdownOptions, MarkdownStreamProcessor, MdreamResult, OutputFormat};
use std::collections::HashMap;

#[cfg(all(test, feature = "markdown"))]
mod tests;

#[derive(Debug, Clone)]
pub struct GroupedList {
  pub ordered: bool,
  pub group_by: String,
  pub tag_overrides: HashMap<String, GroupChild>,
}

#[derive(Debug, Clone)]
pub struct GroupChild {
  pub target: String,
  /// Remove a single item wrapper. Join inline content with this separator.
  pub join_single: Option<String>,
}

impl GroupedLists {
  pub fn definition_list() -> Self {
    let mut lists = Self::default();
    lists.insert(
      "dl".into(),
      GroupedList {
        ordered: false,
        group_by: "dt".into(),
        tag_overrides: HashMap::from([
          (
            "dt".into(),
            GroupChild {
              target: "strong".into(),
              join_single: None,
            },
          ),
          (
            "dd".into(),
            GroupChild {
              target: "li".into(),
              join_single: Some(": ".into()),
            },
          ),
        ]),
      },
    );
    lists
  }

  /// Add a grouped override for a lowercase container name.
  pub fn insert(&mut self, tag: String, list: GroupedList) {
    self
      .0
      .get_or_insert_with(Default::default)
      .rules
      .insert(tag, list);
  }

  // Keep validation and the scanner out of the default converter's hot code.
  #[cold]
  fn prepare(
    mut self,
    options: &HtmlToMarkdownOptions,
    format: OutputFormat,
  ) -> Option<Box<Grouping>> {
    if format != OutputFormat::default() {
      return None;
    }
    let plugins = options.plugins.as_ref();
    if plugins.is_some_and(|p| {
      p.filter.is_some()
        || p.extraction.is_some()
        || p.isolate_main.is_some()
        || p.frontmatter.is_some()
        || p.tailwind.is_some()
    }) {
      return None;
    }
    let groups = self.0.as_mut()?;
    let entries = plugins.and_then(|p| p.tag_overrides.as_ref());
    groups.rules.retain(|name, group| {
      group.valid()
        && !entries.is_some_and(|entries| {
          entries
            .iter()
            .any(|(key, _)| key == name || group.tag_overrides.contains_key(key))
        })
    });
    if groups.rules.is_empty() {
      None
    } else {
      self.0
    }
  }

  /// Convert with scoped grouping. Plugins and other formats keep the source structure.
  pub fn convert(
    self,
    html: &str,
    options: HtmlToMarkdownOptions,
    format: OutputFormat,
  ) -> MdreamResult {
    if self.0.is_none() {
      return crate::html_to_format_result(html, options, format);
    }
    if let Some(mut group) = self.prepare(&options, format) {
      return crate::html_to_format_result(&group.feed(html, true), options, format);
    }
    crate::html_to_format_result(html, options, format)
  }

  /// Create a streaming converter with the same grouping rules.
  pub fn stream(self, options: HtmlToMarkdownOptions, format: OutputFormat) -> GroupedStream {
    GroupedStream {
      grouping: if self.0.is_some() {
        self.prepare(&options, format)
      } else {
        None
      },
      inner: MarkdownStreamProcessor::new_with_format(options, format),
    }
  }

  /// Keep top-level list items together when applying size limits.
  #[cfg(feature = "markdown")]
  pub fn split(
    self,
    html: &str,
    options: HtmlToMarkdownOptions,
    split: &crate::splitter::SplitterOptions,
  ) -> Vec<crate::splitter::MarkdownChunk> {
    let Some(mut group) = self.prepare(&options, OutputFormat::Markdown) else {
      return crate::splitter::html_to_markdown_chunks(html, options, split);
    };
    let input = group.feed(html, true);
    let output = crate::html_to_markdown(&input, options);
    crate::splitter_impl::split_markdown(&output, split, input != html)
  }
}

/// Optional input adapter. The ordinary stream carries no grouping state.
pub struct GroupedStream {
  grouping: Option<Box<Grouping>>,
  inner: MarkdownStreamProcessor,
}

impl GroupedStream {
  pub fn process_chunk(&mut self, chunk: &str) -> String {
    match &mut self.grouping {
      Some(group) => self.inner.process_chunk(&group.feed(chunk, false)),
      None => self.inner.process_chunk(chunk),
    }
  }

  pub fn finish(&mut self) -> String {
    if let Some(group) = self.grouping.as_mut() {
      self.inner.buffer.push_str(&group.feed("", true));
    }
    self.inner.finish()
  }

  pub fn take_extracted(&mut self) -> Option<Vec<crate::types::ExtractedElement>> {
    self.inner.take_extracted()
  }

  pub fn frontmatter(&self) -> Option<Vec<(String, String)>> {
    self.inner.frontmatter()
  }
}

impl GroupedList {
  fn valid(&self) -> bool {
    self.tag_overrides.contains_key(&self.group_by)
      && self.tag_overrides.iter().all(|(key, rule)| {
        let label = key == &self.group_by;
        match rule.target.as_str() {
          "strong" | "b" | "em" | "i" | "span" | "code" => rule.join_single.is_none(),
          "li" => !label,
          "p" | "div" => !label && rule.join_single.is_none(),
          _ => false,
        }
      })
  }
}

/// Optional conversion adapter. An empty set allocates nothing.
#[derive(Default)]
pub struct GroupedLists(Option<Box<Grouping>>);

type Rules = HashMap<String, GroupedList>;

#[derive(Default)]
struct Element {
  name: String,
  start: usize,
  body: usize,
  close: usize,
  end: usize,
  children: Vec<Element>,
}

fn excluded(name: &str) -> bool {
  matches!(name, "td" | "th" | "pre")
}

fn opaque(name: &str) -> bool {
  matches!(
    name,
    "script"
      | "style"
      | "textarea"
      | "title"
      | "iframe"
      | "xmp"
      | "plaintext"
      | "noscript"
      | "noembed"
      | "datalist"
      | "noframes"
  )
}

fn style(name: &str) -> &str {
  match name {
    "b" => "strong",
    "i" => "em",
    _ => name,
  }
}

fn closes_paragraph(name: &str) -> bool {
  matches!(
    name,
    "address"
      | "article"
      | "aside"
      | "blockquote"
      | "center"
      | "dd"
      | "details"
      | "dialog"
      | "div"
      | "dl"
      | "dt"
      | "fieldset"
      | "figcaption"
      | "figure"
      | "footer"
      | "form"
      | "h1"
      | "h2"
      | "h3"
      | "h4"
      | "h5"
      | "h6"
      | "header"
      | "hr"
      | "li"
      | "main"
      | "nav"
      | "ol"
      | "p"
      | "pre"
      | "section"
      | "summary"
      | "table"
      | "ul"
  )
}

struct Render<'a> {
  source: &'a str,
  rules: &'a Rules,
}

impl Render<'_> {
  fn inline(&self, el: &Element) -> bool {
    !self.rules.contains_key(&el.name)
      && !closes_paragraph(&el.name)
      && !matches!(
        el.name.as_str(),
        "caption" | "hgroup" | "menu" | "tbody" | "td" | "tfoot" | "th" | "thead" | "tr"
      )
      && el.children.iter().all(|child| self.inline(child))
  }

  fn attrs(&self, el: &Element) -> &str {
    &self.source[el.start + 1 + el.name.len()..el.body - 1]
  }

  fn original(&self, el: &Element) -> &str {
    &self.source[el.start..el.end]
  }

  fn content(&self, el: &Element, emphasis: &str, paragraphs: bool) -> String {
    // A generated list would close its paragraph.
    if el.name == "p" {
      return self.source[el.body..el.close].to_owned();
    }
    let mut at = el.body;
    let mut result = String::new();
    let mut run = String::new();
    for child in &el.children {
      run.push_str(&self.source[at..child.start]);
      at = child.end;
      let block = paragraphs && !self.inline(child);
      if block {
        if !run.trim().is_empty() {
          result.push_str(&format!("<p>{}</p>", run.trim()));
        }
        run.clear();
      }
      if excluded(&child.name) || opaque(&child.name) {
        run.push_str(self.original(child));
      } else if let Some(rule) = self.rules.get(&child.name) {
        if let Some(nested) = self.list(child, rule) {
          run.push_str(&nested);
        } else if block {
          run.push_str(&format!("<p>{}</p>", self.original(child)));
        } else {
          run.push_str(self.original(child));
        }
      } else if !emphasis.is_empty()
        && style(&child.name) == emphasis
        && self.attrs(child).is_empty()
      {
        // Keep text nodes separate so adjacent fragments cannot form a tag or entity.
        run.push_str("<span>");
        run.push_str(&self.content(child, emphasis, false));
        run.push_str("</span>");
      } else if child.children.is_empty() {
        run.push_str(self.original(child));
      } else {
        run.push_str(&self.source[child.start..child.body]);
        run.push_str(&self.content(child, emphasis, false));
        run.push_str(&self.source[child.close..child.end]);
      }
      if block {
        result.push_str(&run);
        run.clear();
      }
    }
    run.push_str(&self.source[at..el.close]);
    if !paragraphs {
      return run;
    }
    if !run.trim().is_empty() {
      result.push_str(&format!("<p>{}</p>", run.trim()));
    }
    result
  }

  fn visible(&self, el: &Element, text: &mut String, decoded: &mut String) {
    fn append(text: &mut String, raw: &str, decoded: &mut String) {
      if crate::entities::decode_html_entities_into(raw, false, false, decoded) {
        text.push_str(decoded);
      } else {
        text.push_str(raw);
      }
    }
    let mut at = el.body;
    for child in &el.children {
      append(text, &self.source[at..child.start], decoded);
      if !matches!(child.name.as_str(), "script" | "style") && child.close > child.body {
        self.visible(child, text, decoded);
      }
      at = child.end;
    }
    append(text, &self.source[at..el.close], decoded);
  }

  fn separator(&self, label: &Element, sep: &str) -> String {
    let mut text = String::new();
    self.visible(label, &mut text, &mut String::new());
    let suffix = sep.trim_end();
    let join = if text.trim_end().ends_with(suffix) {
      &sep[suffix.len()..]
    } else {
      sep
    };
    join.replace('&', "&amp;").replace('<', "&lt;")
  }

  fn list(&self, el: &Element, rule: &GroupedList) -> Option<String> {
    let label_tag = &rule.tag_overrides.get(&rule.group_by)?.target;
    let mut at = el.body;
    let mut parts = Vec::new();
    for child in &el.children {
      if !self.source[at..child.start].trim().is_empty() {
        return None;
      }
      if child.name != "!--" {
        rule.tag_overrides.get(&child.name)?;
        parts.push(child);
      }
      at = child.end;
    }
    if parts.is_empty() || !self.source[at..el.close].trim().is_empty() {
      return None;
    }
    let mut items = String::new();
    let mut i = 0;
    while i < parts.len() {
      let label = parts[i];
      if label.name != rule.group_by || !label.children.iter().all(|child| self.inline(child)) {
        return None;
      }
      i += 1;
      let first = i;
      while i < parts.len() && parts[i].name != rule.group_by {
        i += 1;
      }
      if i == first {
        return None;
      }
      let title = self.content(label, style(label_tag), false);
      items.push_str(&format!(
        "<li><{label_tag}{}>{}</{label_tag}>",
        self.attrs(label),
        title.trim()
      ));
      let mut bullets = false;
      for body in &parts[first..i] {
        let child = &rule.tag_overrides[&body.name];
        let tag = &child.target;
        if i == first + 1
          && let Some(sep) = &child.join_single
        {
          let block = !body.children.iter().all(|child| self.inline(child));
          let attrs = self.attrs(body);
          let wrapper = if block { "div" } else { "span" };
          if !attrs.is_empty() {
            items.push_str(&format!("<{wrapper}{attrs}>"));
          }
          if !block {
            items.push_str(&self.separator(label, sep));
          }
          items.push_str(self.content(body, "", block).trim());
          if !attrs.is_empty() {
            items.push_str(&format!("</{wrapper}>"));
          }
        } else {
          if (tag == "li") != bullets {
            bullets = !bullets;
            items.push_str(if bullets { "<ul>" } else { "</ul>" });
          }
          let value = self.content(body, "", false);
          items.push_str(&format!("<{tag}{}>{value}</{tag}>", self.attrs(body)));
        }
      }
      if bullets {
        items.push_str("</ul>");
      }
      items.push_str("</li>");
    }
    let list = if rule.ordered { "ol" } else { "ul" };
    Some(format!("<{list}{}>{items}</{list}>", self.attrs(el)))
  }
}

// The ordinary path owns no scanner or tag stack. On overflow forward the
// original bytes until this container closes, even if a nested group is valid.
const MAX_BYTES: usize = 1024 * 1024;

#[derive(Default)]
enum Attribute {
  #[default]
  Name,
  BeforeValue,
  Quoted(u8),
  Unquoted,
}

#[derive(Default)]
pub(crate) struct Grouping {
  rules: Rules,
  source: String,
  cursor: usize,
  scanned: usize,
  attribute: Attribute,
  raw: String,
  blocked: usize,
  paragraph: bool,
  scopes: Vec<String>,
  cell: bool,
  tables: Vec<bool>,
  root: String,
  depth: usize,
  invalid: bool,
  passthrough: bool,
  stack: Vec<Element>,
}

impl Grouping {
  fn tag_end(&mut self, start: usize) -> Option<usize> {
    let comment = self.source[start..].starts_with("<!--");
    let bytes = self.source.as_bytes();
    if comment {
      let at = (start + 4).max(self.scanned);
      for i in at..bytes.len() {
        if bytes[i] == b'>'
          && (i == start + 4 || bytes[..i].ends_with(b"--") || bytes[..i].ends_with(b"--!"))
        {
          return Some(i + 1);
        }
      }
    } else {
      for (i, &c) in bytes.iter().enumerate().skip((start + 1).max(self.scanned)) {
        match self.attribute {
          Attribute::Quoted(q) => {
            if c == q {
              self.attribute = Attribute::Name;
            }
          }
          _ if c == b'>' => return Some(i + 1),
          Attribute::Name if c == b'=' => self.attribute = Attribute::BeforeValue,
          Attribute::BeforeValue if matches!(c, b'"' | b'\'') => {
            self.attribute = Attribute::Quoted(c)
          }
          Attribute::BeforeValue if !c.is_ascii_whitespace() => {
            self.attribute = Attribute::Unquoted
          }
          Attribute::Unquoted if c.is_ascii_whitespace() => self.attribute = Attribute::Name,
          _ => {}
        }
      }
    }
    self.scanned = bytes.len();
    None
  }

  fn append(
    &mut self,
    name: String,
    start: usize,
    end: usize,
    close: bool,
    single: bool,
  ) -> Option<Element> {
    if let Some(top) = self.stack.last()
      && matches!(top.name.as_str(), "p" | "li")
      && self.stack.len() >= 2
      && (if close {
        self.stack[self.stack.len() - 2].name == name
      } else if top.name == "p" {
        closes_paragraph(&name)
      } else {
        top.name == name
      })
    {
      let mut child = self.stack.pop()?;
      child.close = start;
      child.end = start;
      self.stack.last_mut()?.children.push(child);
    }
    let len = self.stack.len();
    // A configured sibling cannot implicitly close an arbitrary source element.
    if len >= 2
      && matches!(self.stack[len - 1].name.as_str(), "dt" | "dd")
      && (if close {
        name == self.stack[len - 2].name
      } else {
        matches!(name.as_str(), "dt" | "dd")
      })
    {
      let mut child = self.stack.pop()?;
      child.close = start;
      child.end = start;
      self.stack.last_mut()?.children.push(child);
    }
    let el = if close {
      let mut el = self.stack.pop()?;
      if el.name != name {
        self.invalid = true;
        return None;
      }
      el.close = start;
      el.end = end;
      el
    } else {
      let el = Element {
        name,
        start,
        body: end,
        close: end,
        end,
        children: Vec::new(),
      };
      if !single {
        self.stack.push(el);
        return None;
      }
      el
    };
    if let Some(parent) = self.stack.last_mut() {
      parent.children.push(el);
      None
    } else {
      Some(el)
    }
  }

  #[inline(never)]
  pub(crate) fn feed(&mut self, chunk: &str, last: bool) -> String {
    if self.passthrough {
      return chunk.to_owned();
    }
    self.source.push_str(chunk);
    let mut output = String::new();
    let mut base = 0;
    while self.cursor < self.source.len() {
      let Some(delta) = self.source[self.cursor..].find('<') else {
        self.cursor = self.source.len();
        break;
      };
      let start = self.cursor + delta;
      self.cursor = start;
      let close = self.source.as_bytes().get(start + 1) == Some(&b'/');
      let from = start + 1 + usize::from(close);
      let Some(&first) = self.source.as_bytes().get(from) else {
        break;
      };
      if !self.raw.is_empty() {
        if close && self.source.len() - from < self.raw.len() {
          break;
        }
        if !close
          || !self.source.as_bytes()[from..from + self.raw.len()]
            .eq_ignore_ascii_case(self.raw.as_bytes())
        {
          self.cursor += 1;
          continue;
        }
      }
      if !first.is_ascii_alphabetic() && first != b'!' && first != b'?' {
        self.cursor += 1;
        continue;
      }
      let token_end = self.tag_end(start);
      if self.scopes.len() + self.tables.len() >= 64
        || token_end.unwrap_or(self.source.len()) - start > MAX_BYTES
      {
        self.passthrough = true;
        output.push_str(&self.source[base..]);
        self.source = String::new();
        self.stack.clear();
        return output;
      }
      let Some(end) = token_end else {
        break;
      };
      self.cursor = end;
      self.scanned = 0;
      let name = if self.source[start..].starts_with("<!--") {
        "!--".into()
      } else {
        self.source[from..end - 1]
          .split([' ', '\t', '\n', '\x0c', '\r', '/'])
          .next()
          .unwrap_or_default()
          .to_ascii_lowercase()
      };
      let slash =
        self.source.as_bytes()[end - 2] == b'/' && !matches!(self.attribute, Attribute::Unquoted);
      self.attribute = Attribute::Name;
      let single = !close
        && (slash
          || matches!(
            name.as_str(),
            "!--"
              | "area"
              | "base"
              | "br"
              | "col"
              | "embed"
              | "hr"
              | "img"
              | "input"
              | "keygen"
              | "link"
              | "meta"
              | "param"
              | "source"
              | "track"
              | "wbr"
          ));
      if !self.raw.is_empty() && name != self.raw {
        continue;
      }
      if opaque(&name) && !single {
        self.raw = if close { String::new() } else { name.clone() };
      }
      // Preserve the outer paragraph across nested button-scope boundaries.
      if self.root.is_empty() && self.paragraph {
        if !single
          && matches!(
            name.as_str(),
            "button" | "template" | "html" | "caption" | "td" | "th"
          )
        {
          if !close {
            self.scopes.push(name);
          } else if self.scopes.last() == Some(&name) {
            self.scopes.pop();
          }
          continue;
        }
        if !self.scopes.is_empty() {
          continue;
        }
      }
      if name == "table" && !single {
        if close {
          self.cell = self.tables.pop().unwrap_or(false);
        } else {
          self.tables.push(self.cell);
        }
      }
      if matches!(name.as_str(), "tr" | "td" | "th") {
        self.cell = !close && !single && name != "tr";
      }
      if name == "pre" && !single {
        self.blocked = if close {
          self.blocked.saturating_sub(1)
        } else {
          self.blocked + 1
        };
      }
      if name == "p" {
        self.paragraph = !close && !single;
      } else if self.paragraph && !close && closes_paragraph(&name) {
        self.paragraph = false;
      }
      if self.root.is_empty() {
        if self.blocked != 0
          || self.cell
          || close
          || single
          || (self.paragraph && name != "p")
          || !self.rules.contains_key(&name)
        {
          continue;
        }
        output.push_str(&self.source[base..start]);
        base = start;
        self.root.clone_from(&name);
        self.invalid = false;
      }
      if name == self.root && !single {
        if close {
          self.depth -= 1;
        } else {
          self.depth += 1;
        }
      }
      if self.stack.len() >= 64 || end - base > MAX_BYTES {
        self.invalid = true;
      }
      if !self.invalid
        && let Some(el) = self.append(name, start - base, end - base, close, single)
      {
        let source = &self.source[base..end];
        let render = Render {
          source,
          rules: &self.rules,
        };
        match render.list(&el, &self.rules[&self.root]) {
          Some(list) => output.push_str(&list),
          None => output.push_str(source),
        }
      }
      if self.depth == 0 {
        if self.invalid {
          output.push_str(&self.source[base..end]);
        }
        base = end;
        self.root.clear();
        self.stack.clear();
      }
    }
    if self.source.len() - base > MAX_BYTES {
      self.invalid = true;
    }
    if last || self.root.is_empty() || self.invalid {
      let end = if last { self.source.len() } else { self.cursor };
      output.push_str(&self.source[base..end]);
      base = end;
    }
    if base > 0 {
      self.source.drain(..base);
      self.cursor = self.cursor.saturating_sub(base);
      self.scanned = self.scanned.saturating_sub(base);
    }
    output
  }
}
