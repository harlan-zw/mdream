//! Defer renderer events only for a matching container. The parser continues
//! to own raw text, attributes, omitted end tags and stream boundaries.
use super::*;

/// Each group starts with a label and contains one or more body elements.
#[derive(Debug, Clone)]
pub struct GroupedList {
  pub ordered: bool,
  pub group_by: String,
  pub tag_overrides: Vec<GroupChild>,
}

/// The target tag applies only inside its group.
#[derive(Debug, Clone)]
pub struct GroupChild {
  pub name: String,
  pub target: String,
  /// Join a lone inline value to the label instead of nesting a bullet.
  pub join_single: Option<String>,
}

impl GroupedList {
  /// The Node and WASM bridges share a flat array of strings to avoid binding a nested map.
  /// After the list type and label come source/target pairs. An empty target introduces a li separator.
  #[doc(hidden)]
  pub fn from_binding(fields: Vec<String>) -> Option<Self> {
    let mut fields = fields.into_iter();
    let ordered = match fields.next()?.as_str() {
      "ol" => true,
      "ul" => false,
      _ => return None,
    };
    let group_by = fields.next()?;
    let mut tag_overrides = Vec::with_capacity(fields.len() / 2);
    while let Some(name) = fields.next() {
      let mut target = fields.next()?;
      let join_single = if target.is_empty() {
        target.push_str("li");
        Some(fields.next()?)
      } else {
        None
      };
      tag_overrides.push(GroupChild {
        name,
        target,
        join_single,
      });
    }
    Some(Self {
      ordered,
      group_by,
      tag_overrides,
    })
  }
}

#[derive(Default)]
pub(super) struct Groups {
  rules: Vec<(String, GroupedList)>,
  single_tag: Option<u8>,
  items: Option<Vec<(usize, usize)>>,
  frames: Vec<Vec<Part>>,
  bytes: usize,
  fast_text: bool,
}

enum Part {
  Element(ElementNode, Vec<Part>, bool),
  Text(String, bool, bool),
  Cdata(String),
}

fn style(id: u8) -> u8 {
  match id {
    TAG_B => TAG_STRONG,
    TAG_I => TAG_EM,
    _ => id,
  }
}

impl GroupedList {
  fn child(&self, name: &str) -> Option<&GroupChild> {
    self.tag_overrides.iter().find(|c| c.name == name)
  }

  fn valid(&self) -> bool {
    self.child(&self.group_by).is_some()
      && self.tag_overrides.iter().all(|c| {
        let Some(id) = get_tag_id(&c.target) else {
          return false;
        };
        (matches!(
          id,
          TAG_B | TAG_STRONG | TAG_I | TAG_EM | TAG_CODE | TAG_SPAN
        ) || (c.name != self.group_by && matches!(id, TAG_LI | TAG_P | TAG_DIV)))
          && (c.join_single.is_none() || id == TAG_LI)
      })
  }
}

impl Groups {
  // A single built-in rule needs no name lookup for unrelated tags.
  #[inline]
  pub(super) fn accepts(&self, id: Option<u8>) -> bool {
    !self.frames.is_empty() || self.single_tag.is_none() || self.single_tag == id
  }

  fn rule(&self, tag: &ElementNode) -> Option<&GroupedList> {
    let name = tag.name();
    self
      .rules
      .iter()
      .find(|(key, _)| key == name)
      .map(|(_, rule)| rule)
  }

  fn inline(&self, part: &Part) -> bool {
    match part {
      Part::Text(..) | Part::Cdata(_) => true,
      Part::Element(node, children, _) => {
        node.excludes_text_nodes
          || (node.is_inline
            && self.rule(node).is_none()
            && children.iter().all(|p| self.inline(p)))
      }
    }
  }

  fn valid(&self, rule: &GroupedList, children: &[Part]) -> bool {
    let mut bodies = None;
    for part in children {
      match part {
        Part::Text(text, ..) if text.trim().is_empty() => {}
        Part::Element(node, ..) if node.excludes_text_nodes || node.is_non_nesting => return false,
        Part::Element(node, parts, _) if node.name() == rule.group_by => {
          if bodies == Some(false) || !parts.iter().all(|p| self.inline(p)) {
            return false;
          }
          bodies = Some(false);
        }
        Part::Element(node, ..) if bodies.is_some() && rule.child(node.name()).is_some() => {
          bodies = Some(true)
        }
        _ => return false,
      }
    }
    bodies == Some(true)
  }
}

fn visible(parts: &[Part], out: &mut String) {
  for part in parts {
    match part {
      Part::Cdata(value) => out.push_str(value),
      Part::Text(value, encoded, _) => {
        let mut decoded = String::new();
        if *encoded && decode_html_entities_into(value, false, false, &mut decoded) {
          out.push_str(&decoded);
        } else {
          out.push_str(value);
        }
      }
      Part::Element(node, children, _)
        if !node.excludes_text_nodes && node.tag_id != Some(TAG_TEMPLATE) =>
      {
        visible(children, out)
      }
      _ => {}
    }
  }
}

/// Scoped rendering rules. The converter uses its normal parser and stream.
#[derive(Default)]
pub struct GroupedLists(Option<Box<Groups>>);

impl GroupedLists {
  /// Add a container rule. Invalid targets keep their normal rendering.
  pub fn insert(&mut self, name: String, rule: GroupedList) {
    if rule.valid() {
      self
        .0
        .get_or_insert_with(Default::default)
        .rules
        .push((name, rule));
    }
  }

  #[cold]
  fn attach(self, state: &mut ConvertState) {
    let Some(mut groups) = self.0 else { return };
    if !state.is_markdown() || MARKDOWN_ONLY_EDGE {
      return;
    }
    if let Some(p) = &state.options.plugins {
      if p.filter.is_some()
        || p.extraction.is_some()
        || p.tailwind.is_some()
        || p.isolate_main.is_some()
        || p.frontmatter.is_some()
      {
        return;
      }
      if let Some(entries) = &p.tag_overrides {
        groups.rules.retain(|(tag, rule)| {
          !entries
            .iter()
            .any(|(key, _)| tag == key || rule.child(key).is_some())
        });
      }
    }
    if !groups.rules.is_empty() {
      if let [(name, _)] = groups.rules.as_slice() {
        groups.single_tag = get_tag_id(name);
      }
      state.groups = Some(groups);
    }
  }

  pub fn convert(
    self,
    html: &str,
    options: HtmlToMarkdownOptions,
    format: OutputFormat,
  ) -> crate::MdreamResult {
    let mut state = ConvertState::new(options, crate::one_shot_capacity(html.len()), format);
    if self.0.is_some() {
      self.attach(&mut state);
    }
    crate::convert_with_state(html, state)
  }

  pub fn stream(
    self,
    options: HtmlToMarkdownOptions,
    format: OutputFormat,
  ) -> crate::MarkdownStreamProcessor {
    let mut stream = crate::MarkdownStreamProcessor::new_with_format(options, format);
    if self.0.is_some() {
      self.attach(&mut stream.state);
    }
    stream
  }

  /// Keep generated top-level items whole. Ordinary lists keep their usual chunk boundaries.
  #[cfg(feature = "markdown")]
  pub fn split(
    self,
    html: &str,
    options: HtmlToMarkdownOptions,
    opts: &crate::splitter::SplitterOptions,
  ) -> Vec<crate::splitter::MarkdownChunk> {
    let mut state = ConvertState::new(
      options,
      crate::one_shot_capacity(html.len()),
      OutputFormat::Markdown,
    );
    self.attach(&mut state);
    if let Some(g) = &mut state.groups
      && !opts.return_each_line
    {
      g.items = Some(Default::default());
    }
    let consumed = state.process_html(html);
    state.finalize(&html[consumed..]);
    let mut items = state
      .groups
      .take()
      .and_then(|g| g.items)
      .unwrap_or_default();
    // Use line ranges before get_markdown removes fragment link wrappers.
    // The splitter also trims leading whitespace. Scan the sorted boundaries once.
    if !items.is_empty() {
      let text = state.buffer.trim_start();
      let offset = state.buffer.len() - text.len();
      let mut breaks = text.match_indices('\n').peekable();
      let mut line = 0;
      let mut line_at = |position| {
        while breaks.next_if(|(i, _)| i + offset < position).is_some() {
          line += 1;
        }
        line
      };
      for (start, end) in &mut items {
        *start = line_at(*start);
        *end = line_at(*end) + 1;
      }
    }
    let markdown = state.get_markdown();
    crate::splitter::split_items(&markdown, opts, &items)
  }
}

impl ConvertState {
  #[cold]
  pub(super) fn group_open(&mut self, single: bool) -> bool {
    let tag = self.stack.last().unwrap();
    let groups = self.groups.as_ref().unwrap();
    if groups.frames.is_empty()
      && (single
        || self.in_pre
        || self.in_table_cell()
        || self.depth_map[TAG_TEMPLATE as usize] > 0
        || (self.depth_map[TAG_P as usize] > 0 && tag.tag_id != Some(TAG_P))
        || tag.excludes_text_nodes
        || tag.is_non_nesting
        || groups.rule(tag).is_none())
    {
      return false;
    }
    let groups = self.groups.as_mut().unwrap();
    if groups.frames.is_empty() {
      groups.fast_text = self.text_static_ok;
      self.text_static_ok = false;
      groups.bytes = 0;
    }
    groups.bytes += 64
      + tag.name().len()
      + tag
        .attributes
        .iter()
        .map(|(k, v)| k.len() + v.len())
        .sum::<usize>();
    groups.frames.push(Vec::new());
    self.in_non_nesting = tag.is_non_nesting && !single;
    self.has_encoded_html_entity = false;
    self.just_closed_tag = false;
    if groups.frames.len() >= 64 || groups.bytes > 1024 * 1024 {
      self.abort_group();
    }
    true
  }

  #[cold]
  pub(super) fn group_cdata(&mut self, content: &str) -> bool {
    let groups = self.groups.as_mut().unwrap();
    let Some(parts) = groups.frames.last_mut() else {
      return false;
    };
    groups.bytes += content.len();
    parts.push(Part::Cdata(content.to_owned()));
    if groups.bytes > 1024 * 1024 {
      self.abort_group();
    }
    true
  }

  #[cold]
  pub(super) fn group_text(&mut self, text: &mut String, complete: bool) -> bool {
    let groups = self.groups.as_mut().unwrap();
    let Some(parts) = groups.frames.last_mut() else {
      return false;
    };
    groups.bytes += text.len();
    parts.push(Part::Text(
      std::mem::take(text),
      self.has_encoded_html_entity,
      complete,
    ));
    self.has_encoded_html_entity = false;
    self.text_buffer_contains_whitespace = false;
    self.text_buffer_contains_non_whitespace = false;
    self.text_buffer_batchable_len = 0;
    self.text_buffer_has_inline_gfm_hazard = false;
    if groups.bytes > 1024 * 1024 {
      self.abort_group();
    }
    true
  }

  #[cold]
  pub(super) fn group_close(&mut self) -> bool {
    if self.groups.as_ref().unwrap().frames.is_empty() {
      return false;
    }
    self.pop_group(true);
    true
  }

  pub(super) fn abort_group(&mut self) {
    while !self.groups.as_ref().unwrap().frames.is_empty() {
      self.pop_group(false);
    }
  }

  fn pop_group(&mut self, closed: bool) {
    self.stack.retire();
    let node = self.stack.take_retired();
    if let Some(id) = node.tag_id {
      self.depth_map[id as usize] -= 1;
      self.refresh_raw_html_block(id);
    }
    self.depth -= 1;
    self.in_pre = self.depth_map[TAG_PRE as usize] != 0;
    self.in_non_nesting = self.stack.last().is_some_and(|n| n.is_non_nesting);
    self.just_closed_tag = true;
    self.has_encoded_html_entity = false;
    let groups = self.groups.as_mut().unwrap();
    let mut part = Part::Element(node, groups.frames.pop().unwrap(), closed);
    if let Some(parent) = groups.frames.last_mut() {
      parent.push(part);
      return;
    }
    // Reuse the renderer with grouping temporarily detached. An implied
    // close may occur while the parser owns the next tag's attributes.
    let mut groups = self.groups.take().unwrap();
    let mut items = groups.items.take();
    self.text_static_ok = groups.fast_text;
    let attrs = std::mem::take(&mut self.attr_scratch);
    self.render_part(&mut part, closed.then_some(&groups), None, items.as_mut());
    groups.items = items;
    self.attr_scratch = attrs;
    self.groups = Some(groups);
  }

  fn group_tag(&mut self, id: u8) {
    self.attr_scratch.clear();
    // Overrides are keyed by source name. Like an alias, a generated tag keeps
    // its built-in rendering, so its name must match no override.
    self.apply_opening_tag(
      "#grouped",
      Some(id),
      get_tag_handler(id),
      false,
      0,
      false,
      Opening::Replay,
    );
  }

  fn render_text(&mut self, value: &mut String, encoded: bool, complete: bool) {
    self.text_buffer_contains_non_whitespace = !value.trim().is_empty();
    self.text_buffer_contains_whitespace = value.bytes().any(|c| c.is_ascii_whitespace());
    self.text_buffer_has_inline_gfm_hazard = true;
    self.has_encoded_html_entity = encoded;
    self.process_text_buffer_piece(value, complete);
  }

  fn render_part(
    &mut self,
    part: &mut Part,
    groups: Option<&Groups>,
    emphasis: Option<u8>,
    items: Option<&mut Vec<(usize, usize)>>,
  ) {
    match part {
      Part::Text(value, encoded, complete) => self.render_text(value, *encoded, *complete),
      Part::Cdata(value) => self.emit_cdata_content(value),
      Part::Element(node, children, closed) => {
        let mut nested = groups;
        if let Some(g) = groups
          && let Some(rule) = g.rule(node)
        {
          if g.valid(rule, children) {
            self.render_list(g, rule, children, items);
            return;
          }
          nested = None;
        }
        let id = node.tag_id;
        if matches!(id, Some(TAG_PRE | TAG_TD | TAG_TH | TAG_TEMPLATE)) {
          nested = None;
        }
        if emphasis.is_some() && id.map(style) == emphasis {
          self.group_tag(TAG_SPAN);
        } else {
          self.attr_scratch = std::mem::take(&mut node.attributes);
          let handler = id.and_then(get_tag_handler);
          let builtin = node.custom_name().is_none();
          let single = self.tag_is_self_closing(node.name(), id, builtin, handler);
          self.apply_opening_tag(
            node.name(),
            id,
            handler,
            builtin,
            0,
            single,
            Opening::Replay,
          );
        }
        for child in children {
          self.render_part(child, nested, emphasis, None);
        }
        if *closed {
          self.close_node();
        }
      }
    }
  }

  fn render_list(
    &mut self,
    g: &Groups,
    rule: &GroupedList,
    parts: &mut [Part],
    mut items: Option<&mut Vec<(usize, usize)>>,
  ) {
    self.group_tag(if rule.ordered { TAG_OL } else { TAG_UL });
    let mut rows = parts
      .iter_mut()
      .filter(|p| matches!(p, Part::Element(..)))
      .peekable();
    let label = get_tag_id(&rule.child(&rule.group_by).unwrap().target).unwrap();
    let mut text = String::new();
    while let Some(Part::Element(_, title, _)) = rows.next() {
      let before = self.buffer.len();
      self.group_tag(TAG_LI);
      text.clear();
      if let Some(Part::Text(last, ..)) = title.last_mut() {
        last.truncate(last.trim_end().len());
      }
      visible(title, &mut text);
      self.group_tag(label);
      for child in title {
        self.render_part(child, Some(g), Some(style(label)), None);
      }
      self.close_node();
      let mut bullets = false;
      let mut first = true;
      while let Some(Part::Element(node, ..)) = rows.peek() {
        if node.name() == rule.group_by {
          break;
        }
        let Some(Part::Element(node, body, _)) = rows.next() else {
          break;
        };
        let target = rule.child(node.name()).unwrap();
        let id = get_tag_id(&target.target).unwrap();
        let single = first
          && !matches!(rows.peek(),Some(Part::Element(next,..)) if next.name()!=rule.group_by);
        first = false;
        if single && let Some(sep) = &target.join_single {
          if body.iter().all(|part| g.inline(part)) {
            let suffix = sep.trim_end();
            let join = if text.trim_end().ends_with(suffix) {
              &sep[suffix.len()..]
            } else {
              sep
            };
            if !join.is_empty() {
              self.render_text(&mut join.to_owned(), false, true);
            }
            for child in body {
              self.render_part(child, Some(g), None, None);
            }
          } else {
            let mut paragraph = false;
            for child in body {
              if !paragraph && matches!(child, Part::Text(s, ..) if s.trim().is_empty()) {
                continue;
              }
              let inline = g.inline(child);
              if paragraph && !inline {
                self.close_node();
              }
              if !paragraph && inline {
                self.group_tag(TAG_P);
              }
              paragraph = inline;
              self.render_part(child, Some(g), None, None);
            }
            if paragraph {
              self.close_node();
            }
          }
        } else {
          if bullets && id != TAG_LI {
            self.close_node();
          }
          if !bullets && id == TAG_LI {
            self.group_tag(TAG_UL);
          }
          bullets = id == TAG_LI;
          self.group_tag(id);
          for child in body {
            self.render_part(child, Some(g), None, None);
          }
          self.close_node();
        }
      }
      if bullets {
        self.close_node();
      }
      self.close_node();
      if let Some(items) = &mut items {
        let text = self.buffer.get(before..).unwrap_or("");
        let start = before + text.len() - text.trim_start().len();
        let end = before + text.trim_end().len();
        if start < end {
          items.push((start, end));
        }
      }
    }
    self.close_node();
  }
}
