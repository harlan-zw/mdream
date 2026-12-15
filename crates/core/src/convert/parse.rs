//! HTML parsing: tag scanning, node lifecycle, text-buffer processing.

use super::*;

// Keep rich element nodes to the same practical depth as browsers. One exact
// flattened root preserves balanced recovery beyond it without allowing
// untrusted nesting to grow memory forever.
const MAX_ELEMENT_DEPTH: usize = 512;

/// Tags valid inside `<head>` per the HTML parser's "in head" insertion mode.
/// Any other start tag implies the end of `<head>` and the start of the body, so
/// an unclosed head is auto-closed when one appears. Unknown tags (`None`) are
/// treated as body content, matching the spec's "anything else" rule. `<head>` is
/// deliberately excluded: a second/nested head must close the first rather than
/// stack, so malformed `<head><head>...<p>` does not trap body flow under an
/// outer head.
fn is_head_content_tag(tag_id: Option<u8>) -> bool {
  matches!(
    tag_id,
    Some(
      TAG_TITLE
        | TAG_META
        | TAG_LINK
        | TAG_BASE
        | TAG_STYLE
        | TAG_SCRIPT
        | TAG_NOSCRIPT
        | TAG_TEMPLATE
    )
  )
}

/// Start tags that cannot appear inside a `<p>` and therefore imply its end
/// (HTML §13.1.2.4 optional tags + the "in body" insertion mode, where these
/// tags first close an open `<p>` in button scope). Block containers, headings,
/// lists, tables, and the list-item/definition tags all close an open `<p>`.
///
/// A compile-time `[bool; MAX_TAG_ID]` table, not a `match`: this is evaluated
/// for every start tag opened while a `<p>` is on the stack (most inline tags in
/// prose), so the hot path is a single indexed load, matching the table-driven
/// style of `TAG_HANDLERS` and `depth_map`.
const CLOSES_P: [bool; MAX_TAG_ID] = {
  let mut t = [false; MAX_TAG_ID];
  t[TAG_DIV as usize] = true;
  t[TAG_P as usize] = true;
  t[TAG_UL as usize] = true;
  t[TAG_OL as usize] = true;
  t[TAG_DL as usize] = true;
  t[TAG_LI as usize] = true;
  t[TAG_DD as usize] = true;
  t[TAG_DT as usize] = true;
  t[TAG_TABLE as usize] = true;
  t[TAG_H1 as usize] = true;
  t[TAG_H2 as usize] = true;
  t[TAG_H3 as usize] = true;
  t[TAG_H4 as usize] = true;
  t[TAG_H5 as usize] = true;
  t[TAG_H6 as usize] = true;
  t[TAG_BLOCKQUOTE as usize] = true;
  t[TAG_SECTION as usize] = true;
  t[TAG_ARTICLE as usize] = true;
  t[TAG_HEADER as usize] = true;
  t[TAG_FOOTER as usize] = true;
  t[TAG_NAV as usize] = true;
  t[TAG_ASIDE as usize] = true;
  t[TAG_PRE as usize] = true;
  t[TAG_HR as usize] = true;
  t[TAG_FORM as usize] = true;
  t[TAG_FIELDSET as usize] = true;
  t[TAG_FIGURE as usize] = true;
  t[TAG_FIGCAPTION as usize] = true;
  t[TAG_ADDRESS as usize] = true;
  t[TAG_MAIN as usize] = true;
  t[TAG_CENTER as usize] = true;
  t[TAG_DETAILS as usize] = true;
  t[TAG_SUMMARY as usize] = true;
  t[TAG_DIALOG as usize] = true;
  t
};

/// Start tags that can trigger any implied-end-tag recovery branch below. The
/// common inline tags (`code`, `em`, `span`, ...) otherwise skip the whole
/// recovery dispatch instead of loading unrelated depth counters and matching
/// through recovery-only cases on every start tag.
const NEEDS_IMPLIED_END_RECOVERY: [bool; MAX_TAG_ID] = {
  let mut t = CLOSES_P;
  t[TAG_A as usize] = true;
  t[TAG_TD as usize] = true;
  t[TAG_TH as usize] = true;
  t[TAG_TR as usize] = true;
  t[TAG_THEAD as usize] = true;
  t[TAG_TBODY as usize] = true;
  t[TAG_TFOOT as usize] = true;
  t[TAG_OPTION as usize] = true;
  t[TAG_OPTGROUP as usize] = true;
  t[TAG_SELECT as usize] = true;
  t
};

#[inline]
fn closes_p(tag_id: u8) -> bool {
  CLOSES_P[tag_id as usize]
}

#[inline]
fn needs_implied_end_recovery(tag_id: u8) -> bool {
  (tag_id as usize) < MAX_TAG_ID && NEEDS_IMPLIED_END_RECOVERY[tag_id as usize]
}

/// Build a tag lookup table. Sized 256 rather than `MAX_TAG_ID` so indexing by
/// any `u8` is in bounds by construction: no bounds check, no panic path.
const fn tag_set(ids: &[u8]) -> [bool; 256] {
  let mut t = [false; 256];
  let mut i = 0;
  while i < ids.len() {
    t[ids[i] as usize] = true;
    i += 1;
  }
  t
}

/// "Button scope" terminators for closing a `<p>`: scanning up the open stack
/// stops here so a `<p>` outside a table cell is never closed from inside one.
/// `UL`/`OL`/`DL`/`LI` are added (a deviation from the bare spec list) to keep
/// scans short; a `<p>` is always closed before any of these can become its
/// ancestor, so they never hide a closable `<p>`.
const P_SCOPE_BOUNDARY: [bool; 256] = tag_set(&[
  TAG_BUTTON,
  TAG_TD,
  TAG_TH,
  TAG_CAPTION,
  TAG_TABLE,
  TAG_TEMPLATE,
  TAG_HTML,
  TAG_UL,
  TAG_OL,
  TAG_DL,
  TAG_LI,
]);

/// "List item scope" terminators for closing a `<li>`: a new `<li>` closes the
/// previous one only within the same list, never across a nested list or table.
const LI_SCOPE_BOUNDARY: [bool; 256] = tag_set(&[
  TAG_UL,
  TAG_OL,
  TAG_TABLE,
  TAG_TD,
  TAG_TH,
  TAG_CAPTION,
  TAG_TEMPLATE,
  TAG_HTML,
]);

/// Scope terminators for closing a `<dt>`/`<dd>`: each closes the other within
/// the same `<dl>`, never crossing into a nested list or table.
const DL_SCOPE_BOUNDARY: [bool; 256] = tag_set(&[
  TAG_DL,
  TAG_UL,
  TAG_OL,
  TAG_LI,
  TAG_TABLE,
  TAG_TD,
  TAG_TH,
  TAG_CAPTION,
  TAG_TEMPLATE,
  TAG_HTML,
]);

/// "Table cell scope" terminators: a new `<td>`/`<th>` closes the current cell
/// (and any inline content left open inside it), stopping at the row/section.
const CELL_SCOPE_BOUNDARY: [bool; 256] = tag_set(&[
  TAG_TR,
  TAG_THEAD,
  TAG_TBODY,
  TAG_TFOOT,
  TAG_TABLE,
  TAG_CAPTION,
  TAG_TEMPLATE,
  TAG_HTML,
]);

/// Block-level terminators for closing an `<a>`: a nested `<a>` closes the open
/// one (HTML forbids nested anchors — the adoption agency closes the outer),
/// but only within the same block so a stray open `<a>` in another block is left
/// alone. Closing intervening inline formatting matches the spec's reconstruction.
const A_SCOPE_BOUNDARY: [bool; 256] = tag_set(&[
  TAG_P,
  TAG_DIV,
  TAG_LI,
  TAG_UL,
  TAG_OL,
  TAG_DL,
  TAG_DD,
  TAG_DT,
  TAG_TABLE,
  TAG_TD,
  TAG_TH,
  TAG_TR,
  TAG_CAPTION,
  TAG_BLOCKQUOTE,
  TAG_SECTION,
  TAG_ARTICLE,
  TAG_HEADER,
  TAG_FOOTER,
  TAG_NAV,
  TAG_ASIDE,
  TAG_MAIN,
  TAG_FORM,
  TAG_FIELDSET,
  TAG_FIGURE,
  TAG_BUTTON,
  TAG_H1,
  TAG_H2,
  TAG_H3,
  TAG_H4,
  TAG_H5,
  TAG_H6,
  TAG_TEMPLATE,
  TAG_HTML,
]);

/// Close targets use the same table form so the scan loop makes no indirect call.
const TARGET_A: [bool; 256] = tag_set(&[TAG_A]);
const TARGET_P: [bool; 256] = tag_set(&[TAG_P]);
const TARGET_LI: [bool; 256] = tag_set(&[TAG_LI]);
const TARGET_CELL: [bool; 256] = tag_set(&[TAG_TD, TAG_TH]);
const TARGET_DT_DD: [bool; 256] = tag_set(&[TAG_DT, TAG_DD]);

const ROW_CLOSEABLE: [bool; 256] = tag_set(&[TAG_TD, TAG_TH, TAG_TR]);

const SECTION_CLOSEABLE: [bool; 256] = tag_set(&[
  TAG_TD,
  TAG_TH,
  TAG_TR,
  TAG_THEAD,
  TAG_TBODY,
  TAG_TFOOT,
  TAG_CAPTION,
]);

/// Allows one optional space, so `display:none` and `display: none` both match.
#[inline]
fn style_value_at(bytes: &[u8], index: usize, prop: &[u8]) -> Option<usize> {
  let end = index + prop.len();
  if end > bytes.len() || &bytes[index..end] != prop {
    return None;
  }
  Some(end + usize::from(bytes.get(end) == Some(&SPACE_CHAR)))
}

/// Single pass over the declarations, dispatching on the property's first byte.
fn style_hides(style: &str) -> bool {
  let bytes = style.as_bytes();
  let mut index = 0usize;
  while index < bytes.len() {
    match bytes[index] {
      b'd' => {
        if let Some(value) = style_value_at(bytes, index, b"display:")
          && bytes[value..].starts_with(b"none")
        {
          return true;
        }
      }
      b'v' => {
        if let Some(value) = style_value_at(bytes, index, b"visibility:")
          && bytes[value..].starts_with(b"hidden")
        {
          return true;
        }
      }
      b'p' => {
        if let Some(value) = style_value_at(bytes, index, b"position:")
          && (bytes[value..].starts_with(b"absolute") || bytes[value..].starts_with(b"fixed"))
        {
          return true;
        }
      }
      _ => {}
    }
    index += 1;
  }
  false
}

/// Whether an element is visually hidden, so the filter should drop it and its
/// subtree: inline `display:none` / `visibility:hidden` / `position:absolute|fixed`,
/// or the `hidden` attribute (except `hidden="until-found"`).
///
/// Matches the actual `display:`/`visibility:`/`position:` declaration (not bare
/// keywords like `fixed`, which would false-match e.g. `background-attachment:fixed`)
/// and both unspaced and `: `-spaced forms. Allocation-free; uppercased
/// properties (rare in inline styles) are not handled.
fn is_hidden(node: &ElementNode) -> bool {
  if let Some(style) = node.attributes.get("style")
    && style_hides(style)
  {
    return true;
  }
  // The `hidden` attribute hides the element unless it's the revealable
  // `until-found` state (an enumerated keyword, so ASCII case-insensitive).
  matches!(node.attributes.get("hidden"), Some(v) if !v.eq_ignore_ascii_case("until-found"))
}

impl ConvertState {
  /// Open the frame of a `<ul>`/`<ol>`.
  ///
  /// `tracked` says whether the list takes part in sibling marker tracking.
  /// An inline list without overrides does not, and carries the enclosing
  /// list's character so its items read the marker they did before.
  #[inline(never)]
  fn push_list_frame(&mut self, ordered: bool, skip_node: bool, tracked: bool) {
    let selected = if !tracked {
      self.list_frames.last().map_or(0, |frame| frame.selected)
    } else if skip_node {
      if ordered { b'.' } else { b'-' }
    } else {
      self.next_list_marker(ordered)
    };
    self.list_frames.push(ListFrame {
      item_count: 0,
      selected,
      written: 0,
      tracked,
    });
  }

  /// Close the frame of a `<ul>`/`<ol>`. An empty list writes nothing, leaving
  /// the one before it in place.
  #[inline(never)]
  fn close_list_frame(&mut self) {
    if let Some(frame) = self.list_frames.pop()
      && frame.tracked
      && frame.written != 0
    {
      self.sibling_list_marker = frame.written;
      self.sibling_list_depth = self.depth_map[TAG_LI as usize];
      self.sibling_list_quotes = self.blockquotes.len();
      self.list_gap_from = self.buffer.len();
    }
  }

  /// End the run of a list that was inside a quote which just closed.
  #[inline]
  fn close_quoted_list_run(&mut self) {
    // The quote's frame is gone, and the list before it was inside.
    if self.sibling_list_quotes > self.blockquotes.len() {
      self.sibling_list_marker = 0;
    }
  }

  /// The innermost list frame that takes part in marker tracking, mutable.
  #[inline]
  pub(super) fn last_tracked_list_frame_mut(&mut self) -> Option<&mut ListFrame> {
    self
      .list_frames
      .iter_mut()
      .rev()
      .find(|frame| frame.tracked)
  }

  /// The tag id a `tagOverrides` alias gives a start or end tag name. Callers
  /// test `has_tag_overrides` first, so none of this is inlined into the
  /// unconfigured parser. Built-in names use the existing index; only custom
  /// names scan the keys.
  #[inline(never)]
  pub(crate) fn alias_tag_id(&self, tag_name: &str, builtin_tag_id: Option<u8>) -> Option<u8> {
    #[cfg(test)]
    self.alias_lookups.set(self.alias_lookups.get() + 1);
    let overrides = self.options.plugins.as_ref()?.tag_overrides.as_ref();
    let config = match builtin_tag_id {
      Some(id) => Self::override_by_id(overrides, self.override_idx.as_deref(), id),
      None => overrides?
        .iter()
        .find(|(key, _)| key == tag_name)
        .map(|(_, config)| config),
    };
    config?.alias_tag_id
  }

  fn matches_overflow_tag(&self, tag_name: &str, tag_id: Option<u8>, is_builtin: bool) -> bool {
    if is_builtin {
      self.overflow_tag_id == tag_id
    } else {
      self.overflow_custom_name.as_deref() == Some(tag_name)
    }
  }

  fn enter_overflow(
    &mut self,
    tag_name: &str,
    tag_id: Option<u8>,
    is_builtin: bool,
    tag_handler: Option<&TagHandler>,
    included: bool,
  ) {
    self.overflow_tag_id = is_builtin.then_some(tag_id).flatten();
    self.overflow_custom_name = (!is_builtin).then(|| tag_name.to_string());
    self.overflow_same_name_depth = 1;
    self.overflow_included = included;
    if tag_handler.is_some_and(|handler| handler.is_non_nesting) {
      self.overflow_raw_name = Some(tag_name.to_string());
      self.overflow_raw_excludes_text =
        tag_handler.is_some_and(|handler| handler.excludes_text_nodes);
    }
  }

  fn clear_overflow(&mut self) {
    self.overflow_tag_id = None;
    self.overflow_custom_name = None;
    self.overflow_same_name_depth = 0;
    self.overflow_included = false;
    self.overflow_raw_name = None;
    self.overflow_raw_excludes_text = false;
  }

  fn matches_opaque_tag(&self, tag_name: &str) -> bool {
    self
      .overflow_opaque_name
      .as_deref()
      .is_some_and(|name| name.eq_ignore_ascii_case(tag_name))
  }

  fn enter_opaque_overflow(&mut self, tag_name: &str, tag_handler: Option<&TagHandler>) {
    self.overflow_opaque_name = Some(tag_name.to_string());
    self.overflow_opaque_depth = 1;
    if tag_handler.is_some_and(|handler| handler.is_non_nesting) {
      self.overflow_raw_name = Some(tag_name.to_string());
      self.overflow_raw_excludes_text =
        tag_handler.is_some_and(|handler| handler.excludes_text_nodes);
    }
  }

  fn clear_opaque_overflow(&mut self) {
    self.overflow_opaque_name = None;
    self.overflow_opaque_depth = 0;
  }

  fn overflow_plugin_mode(
    &self,
    tag_name: &str,
    tag_id: Option<u8>,
    is_builtin: bool,
    attributes: &crate::types::Attributes,
    tag_handler: Option<&TagHandler>,
  ) -> u8 {
    if !self.has_filter() && !self.has_tailwind() {
      return 0;
    }
    if self.hidden_since_depth.is_some()
      || self.depth_map[TAG_TEMPLATE as usize] > 0
      || self
        .stack
        .last()
        .and_then(|node| node.tailwind())
        .is_some_and(|tailwind| tailwind.hidden)
    {
      return 1;
    }
    let handler = tag_handler.copied().unwrap_or(TagHandler {
      is_self_closing: false,
      is_non_nesting: false,
      collapses_inner_white_space: false,
      is_inline: true,
      spacing: Some(NO_SPACING),
      excludes_text_nodes: false,
      wanted_attrs: ATTR_NONE,
    });
    let node = ElementNode {
      attributes: attributes.clone(),
      extras: NodeExtras::for_tag(is_builtin, tag_name),
      depth: self.depth + 1,
      index: 0,
      current_walk_index: 0,
      child_text_node_index: 0,
      tag_id,
      contains_whitespace: false,
      excluded_from_markdown: false,
      enter_skipped: false,
      is_inline: handler.is_inline,
      excludes_text_nodes: handler.excludes_text_nodes,
      is_non_nesting: handler.is_non_nesting,
      collapses_inner_white_space: handler.collapses_inner_white_space,
      spacing: handler.spacing,
    };
    if self.has_tailwind()
      && node
        .attributes
        .get_bit(ATTR_CLASS)
        .is_some_and(|class| process_tailwind_classes(class).2)
    {
      return 1;
    }
    if !self.has_filter() {
      return 0;
    }
    if is_hidden(&node)
      || self
        .filter_exclude_parsed
        .iter()
        .any(|(_, parsed)| matches_selector_list(&node, parsed))
    {
      return 1;
    }
    u8::from(
      self
        .filter_include_parsed
        .iter()
        .any(|(_, parsed)| matches_selector_list(&node, parsed)),
    ) * 2
  }

  pub(crate) fn process_text_buffer(&mut self, text_buffer: &mut String) {
    // `in_pre` is tested first, so text outside `<pre>` pays one check.
    if self.in_pre {
      if self.pre_text_node_fast_path_ok() {
        self.process_plain_text_node::<true>(text_buffer);
        return;
      }
    } else if self.text_node_fast_path_ok() {
      self.process_plain_text_node::<false>(text_buffer);
      return;
    }
    self.process_text_buffer_piece(text_buffer, true);
  }

  /// Gate for [`Self::process_plain_text_node`]: no per-node state needs the general path.
  #[inline(always)]
  fn text_node_fast_path_ok(&self) -> bool {
    self.text_fast_path_ok()
      && self.overflow_tag_id.is_none()
      && self.overflow_opaque_depth == 0
      && !self.overflow_raw_excludes_text
      && self.extraction_tracked.is_empty()
      // Tailwind-wrapped text takes the general path.
      && self.stack.last().is_none_or(|parent| {
        parent.tag_id != Some(TAG_TITLE) && (!self.has_tailwind() || parent.tailwind().is_none())
      })
  }

  /// Gate for `process_plain_text_node::<true>`: Markdown text in an open `<pre>`.
  /// Lists, quotes and tables add indent, prefixes or cell folding, so they stay general.
  #[inline(always)]
  fn pre_text_node_fast_path_ok(&self) -> bool {
    self.in_pre
      && self.text_static_ok
      && self.fast_paths_enabled()
      && self.caption_boundary == CaptionBoundary::None
      && self.caption_frames.is_empty()
      && !self.list_rule_pending
      && !self.heading_break_pending
      && !self.pending_inline_whitespace
      && !self.pending_raw_html_boundary
      && !self.pre_fence_pending
      && self.depth_map[TAG_LI as usize] == 0
      && self.depth_map[TAG_BLOCKQUOTE as usize] == 0
      && self.depth_map[TAG_TABLE as usize] == 0
      && !self.in_table_cell()
      && !self.in_raw_html_block()
      && self.overflow_tag_id.is_none()
      && self.overflow_opaque_depth == 0
      && !self.overflow_raw_excludes_text
      && self.extraction_tracked.is_empty()
      && self.stack.last().is_none_or(|parent| {
        parent.tag_id != Some(TAG_TITLE) && (!self.has_tailwind() || parent.tailwind().is_none())
      })
  }

  /// Whether the isolate-main window excludes text. Only with `has_isolate_main`.
  #[inline(always)]
  fn isolate_main_excludes(&self) -> bool {
    if self.isolate_main_found {
      self.isolate_main_closed
    } else if self.isolate_first_header_depth.is_none() {
      self.depth_map[TAG_HEAD as usize] == 0
    } else {
      self.isolate_after_footer
    }
  }

  /// A blank that opens an inline element can be the only word separator,
  /// whether the element writes a delimiter, like `<strong>`, or nothing, like
  /// a `<span>`. The output decides where it goes, or that it writes nothing.
  /// Kept out of line: only blanks reach it, and inlined it slows every text
  /// node.
  #[inline(never)]
  fn keeps_leading_blank(&self) -> bool {
    self.stack.last().is_some_and(|node| node.is_inline)
  }

  /// A whitespace-only blank at an inline fragment root is a word separator the
  /// output places. Mirrors the JS engine's `inlineAtRoot`.
  #[inline(always)]
  fn inline_at_root(&self, contains_non_whitespace: bool) -> bool {
    !contains_non_whitespace
      && self.first_block_parent_index == Some(0)
      && self.block_parent_indices.is_empty()
      && self.stack.first().is_some_and(|node| node.is_inline)
  }

  /// Depth and walk index for an emitted text node, plus its hazard flag.
  #[inline(always)]
  fn begin_text_emit(&mut self, text: &str, has_inline_gfm_hazard: bool) -> (usize, usize) {
    let depth = self.depth;
    let index = self
      .stack
      .last()
      .map_or(0, |n| n.current_walk_index as usize);
    self.text_buffer_has_inline_gfm_hazard = has_inline_gfm_hazard;
    if self.link.empty_text_pending && !text.trim().is_empty() {
      self.link.empty_text_pending = false;
    }
    (depth, index)
  }

  #[inline(always)]
  fn advance_text_node_counters(&mut self, first_block_parent_index: Option<usize>) {
    if let Some(parent) = self.stack.last_mut() {
      parent.current_walk_index += 1;
    }
    let up_to = first_block_parent_index.unwrap_or(0);
    for idx in up_to..self.stack.len() {
      self.stack[idx].child_text_node_index += 1;
    }
  }

  /// [`Self::process_text_buffer_piece`] for the fast-path gates. `IN_PRE` selects
  /// the `<pre>` rules: whitespace-only text is code, only line breaks lead-trim,
  /// and decoded references are not protected.
  #[inline(never)]
  fn process_plain_text_node<const IN_PRE: bool>(&mut self, text_buffer: &mut String) {
    self.process_plain_text_body(text_buffer, IN_PRE);
  }

  /// Body of `process_plain_text_node`. Native inlines it into each const
  /// instance. On wasm32 both instances share this one copy and `in_pre` is a
  /// runtime flag.
  #[cfg_attr(not(target_arch = "wasm32"), inline(always))]
  #[cfg_attr(target_arch = "wasm32", inline(never))]
  fn process_plain_text_body(&mut self, text_buffer: &mut String, in_pre: bool) {
    debug_assert!(if in_pre {
      self.pre_text_node_fast_path_ok()
    } else {
      self.text_node_fast_path_ok()
    });
    let contains_non_whitespace = self.text_buffer_contains_non_whitespace;
    let contains_whitespace = self.text_buffer_contains_whitespace;
    let has_inline_gfm_hazard =
      self.text_buffer_has_inline_gfm_hazard || self.has_encoded_html_entity;
    self.text_buffer_contains_non_whitespace = false;
    self.text_buffer_contains_whitespace = false;
    self.text_buffer_batchable_len = 0;
    self.text_buffer_has_inline_gfm_hazard = false;

    let (mut excludes_text_nodes, child_text_node_index) = match self.stack.last() {
      Some(parent) => (
        parent.excludes_text_nodes || (!self.overflow_included && parent.excluded_from_markdown),
        parent.child_text_node_index,
      ),
      None => (false, 0),
    };

    if self.has_isolate_main() && self.isolate_main_excludes() {
      excludes_text_nodes = true;
    }

    // Whitespace-only text inside `<pre>` is code, so the general path keeps it.
    let is_leading_blank =
      !in_pre && !contains_non_whitespace && child_text_node_index == 0 && !self.stack.is_empty();
    if is_leading_blank && (self.is_html() || !self.keeps_leading_blank()) {
      return;
    }
    if text_buffer.is_empty() {
      return;
    }

    let first_block_parent_index = self.first_block_parent_index;

    // Excluded text emits nothing, so the copy, the whitespace trim and the
    // entity decode would only build a string nothing reads. The counters
    // still advance, as they do for emitted text; a leading blank counts as
    // dropped.
    if excludes_text_nodes {
      self.has_encoded_html_entity = false;
      if !is_leading_blank {
        self.advance_text_node_counters(first_block_parent_index);
      }
      return;
    }

    let first_block_child_text_count =
      first_block_parent_index.map_or(0, |idx| self.stack[idx].child_text_node_index);

    let mut text = std::mem::take(text_buffer);
    let is_first_text_in_block = first_block_child_text_count == 0
      && (first_block_parent_index.is_some()
        || self
          .buffer
          .as_bytes()
          .last()
          .is_none_or(|&last| last == b'\n'));
    if contains_whitespace
      && ((is_first_text_in_block && !self.inline_at_root(contains_non_whitespace))
        || (!is_leading_blank && self.leads_link_label()))
    {
      let bytes = text.as_bytes();
      let mut start = 0;
      while start < bytes.len()
        && (if in_pre {
          bytes[start] == NEWLINE_CHAR || bytes[start] == CARRIAGE_RETURN_CHAR
        } else {
          is_whitespace(bytes[start])
        })
      {
        start += 1;
      }
      if start > 0 {
        text.drain(..start);
      }
    }
    if is_leading_blank && text.is_empty() {
      *text_buffer = text;
      return;
    }

    // Only raw HTML leaves decoded references unprotected. Inside `<pre>` none are.
    if self.has_encoded_html_entity {
      let protect = !in_pre && !self.raw_html_block_open;
      if decode_html_entities_into(&text, false, protect, &mut self.entity_buffer) {
        std::mem::swap(&mut text, &mut self.entity_buffer);
      }
      self.has_encoded_html_entity = false;
    }

    // The output places a leading blank as a word separator; the counters stay
    // as if it were dropped, so it is no content of the element.
    if is_leading_blank {
      if !excludes_text_nodes {
        self.place_leading_blank();
      }
      text.clear();
      *text_buffer = text;
      return;
    }

    if !excludes_text_nodes {
      let (depth, index) = self.begin_text_emit(&text, has_inline_gfm_hazard);
      self.emit_plain_text_inline(&text, contains_whitespace, depth, index, in_pre);
    }

    text.clear();
    *text_buffer = text;

    self.advance_text_node_counters(first_block_parent_index);
  }

  /// Emit buffered text. Internal size flushes split one source text node into
  /// pieces, so they defer advancing the parent's child index until the run ends.
  pub(crate) fn process_text_buffer_piece(
    &mut self,
    text_buffer: &mut String,
    completes_text_node: bool,
  ) {
    #[cfg(feature = "grouped")]
    if !MARKDOWN_ONLY_EDGE
      && self.groups.is_some()
      && self.group_text(text_buffer, completes_text_node)
    {
      return;
    }
    let contains_non_whitespace = self.text_buffer_contains_non_whitespace;
    let contains_whitespace = self.text_buffer_contains_whitespace;
    let has_inline_gfm_hazard =
      self.text_buffer_has_inline_gfm_hazard || self.has_encoded_html_entity;
    self.text_buffer_contains_non_whitespace = false;
    self.text_buffer_contains_whitespace = false;
    self.text_buffer_batchable_len = 0;
    self.text_buffer_has_inline_gfm_hazard = false;

    // No parent element means this is a top-level (root) text node, e.g. the
    // leading `foo ` in the fragment `foo <sup>bar</sup>`. Such text must
    // still be emitted rather than dropped (issue #93).
    let overflow_excludes_text = self
      .overflow_tag_id
      .and_then(get_tag_handler)
      .is_some_and(|handler| handler.excludes_text_nodes);
    let mut excludes_text_nodes = self.overflow_opaque_depth > 0
      || self.overflow_raw_excludes_text
      || overflow_excludes_text
      || self.stack.last().is_some_and(|parent| {
        parent.excludes_text_nodes || (!self.overflow_included && parent.excluded_from_markdown)
      });

    if self.has_isolate_main() && self.isolate_main_excludes() {
      excludes_text_nodes = true;
    }

    let in_title = self
      .stack
      .last()
      .is_some_and(|p| p.tag_id == Some(TAG_TITLE));
    let capture_title =
      in_title && self.has_frontmatter() && self.frontmatter_in_head && !excludes_text_nodes;
    // `<title>` is document metadata that browsers never render. Its text
    // still reaches frontmatter and extraction, but never the output.
    if in_title {
      excludes_text_nodes = true;
    }

    let in_pre_tag = self.in_pre;
    let child_text_node_index = self.stack.last().map_or(0, |n| n.child_text_node_index);

    // Whitespace-only text before an element's first child is indentation and
    // can be dropped, unless it parts words in inline content after
    // earlier text. At the fragment root it can instead separate adjacent
    // inline siblings, so emit it and let the output layer trim or absorb it at
    // leading/trailing and block boundaries.
    let is_leading_blank = !in_pre_tag
      && !contains_non_whitespace
      && child_text_node_index == 0
      && !self.stack.is_empty();
    if is_leading_blank && (self.is_html() || !self.keeps_leading_blank()) {
      return;
    }
    if text_buffer.is_empty() {
      return;
    }

    let first_block_parent_index = self.first_block_parent_index;
    let first_block_child_text_count =
      first_block_parent_index.map_or(0, |idx| self.stack[idx].child_text_node_index);

    let mut text = std::mem::take(text_buffer);
    let mut tailwind_prefix = None;
    let mut tailwind_suffix = None;
    // An `html` stream hands out its whole buffer each chunk, so an empty buffer
    // there only means a document start when nothing was yielded before it.
    let is_first_text_in_block = first_block_child_text_count == 0
      && (first_block_parent_index.is_some()
        || match self.buffer.as_bytes().last() {
          Some(&last) => last == b'\n',
          None => !self.is_html() || self.flushed_tail[1] == b'\n',
        });
    if contains_whitespace
      && ((is_first_text_in_block && !self.inline_at_root(contains_non_whitespace))
        || (!is_leading_blank && !in_pre_tag && self.leads_link_label()))
    {
      let mut start = 0;
      let bytes = text.as_bytes();
      while start < bytes.len()
        && (if in_pre_tag {
          bytes[start] == NEWLINE_CHAR || bytes[start] == CARRIAGE_RETURN_CHAR
        } else {
          is_whitespace(bytes[start])
        })
      {
        start += 1;
      }
      if start > 0 {
        // Inline text at a line start is trimmed for output, not extraction.
        if first_block_parent_index.is_none() {
          let current_depth = self.stack.len();
          for tracked in &mut self.extraction_tracked {
            if tracked.stack_depth <= current_depth {
              tracked.text_content.push_str(&text[..start]);
            }
          }
        }
        text.drain(..start);
      }
    }
    if is_leading_blank && text.is_empty() {
      *text_buffer = text;
      return;
    }

    if self.has_encoded_html_entity {
      let protect_decoded_entity_references = !in_title
        && self.is_markdown()
        && self.depth_map[TAG_PRE as usize] == 0
        && self.depth_map[TAG_CODE as usize] == 0
        && !self.in_raw_html_block();
      if decode_html_entities_into(
        &text,
        false,
        protect_decoded_entity_references,
        &mut self.entity_buffer,
      ) {
        std::mem::swap(&mut text, &mut self.entity_buffer);
      }
      self.has_encoded_html_entity = false;
    }

    if capture_title {
      let val = text.trim();
      if !val.is_empty() {
        self.frontmatter_title = Some(val.to_string());
      }
    }

    if self.has_tailwind()
      && let Some(parent) = self.stack.last()
      && let Some(tw) = parent.tailwind()
    {
      if tw.hidden {
        excludes_text_nodes = true;
      } else if !excludes_text_nodes && !self.writes_code_text() {
        tailwind_prefix.clone_from(&tw.prefix);
        tailwind_suffix.clone_from(&tw.suffix);
      }
    }

    if !self.extraction_tracked.is_empty() {
      let current_depth = self.stack.len();
      for tracked in &mut self.extraction_tracked {
        if tracked.stack_depth <= current_depth {
          tracked.text_content.push_str(&text);
        }
      }
    }

    // The output places a leading blank as a word separator; the counters stay
    // as if it were dropped, so it is no content of the element.
    if is_leading_blank {
      if !excludes_text_nodes {
        self.place_leading_blank();
      }
      text.clear();
      *text_buffer = text;
      return;
    }

    if !excludes_text_nodes {
      let (depth, index) = self.begin_text_emit(&text, has_inline_gfm_hazard);
      // Fast-context nodes take `process_plain_text_node`; this is the rare rest.
      self.emit_text_with_generated_markdown(
        &text,
        contains_whitespace,
        depth,
        index,
        tailwind_prefix.as_deref(),
        tailwind_suffix.as_deref(),
      );
    }

    // Recover String allocation
    text.clear();
    *text_buffer = text;

    if completes_text_node {
      self.advance_text_node_counters(first_block_parent_index);
    }
  }

  /// Close open nodes from the top of the stack up to and including the nearest
  /// node matching `target`, but only if it is found before `boundary` (in which
  /// case nothing is closed). Implements implied end tags for `<p>`, `<li>`, and
  /// `<dt>`/`<dd>`: the intervening unmatched nodes (inline formatting, unknown
  /// elements) are closed along the way, mirroring the spec's "generate implied
  /// end tags" step.
  fn close_implied_to(&mut self, target: &[bool; 256], boundary: &[bool; 256]) {
    if self.overflow_same_name_depth > 0 {
      if let Some(id) = self.overflow_tag_id {
        if target[id as usize] {
          self.clear_overflow();
          return;
        }
        if boundary[id as usize] {
          return;
        }
      }
      self.clear_overflow();
    }
    let mut close_count = 0usize;
    let mut found = false;
    for node in self.stack.iter().rev() {
      match node.tag_id {
        Some(id) if target[id as usize] => {
          close_count += 1;
          found = true;
          break;
        }
        Some(id) if boundary[id as usize] => break,
        _ => close_count += 1,
      }
    }
    if found {
      for _ in 0..close_count {
        self.close_node();
      }
    }
  }

  /// Close open table-internal nodes (cells, rows, sections) from the top while
  /// they match `closeable`, stopping at the first node that does not (e.g. the
  /// enclosing `<table>`). Implements implied end tags for `<tr>` (closes an open
  /// cell + row) and `<thead>`/`<tbody>`/`<tfoot>` (closes cell + row + section).
  fn close_table_context(&mut self, closeable: &[bool; 256]) {
    if self.overflow_same_name_depth > 0 {
      let close_root = self
        .overflow_tag_id
        .is_some_and(|id| closeable[id as usize]);
      if !close_root {
        return;
      }
      self.clear_overflow();
    }

    // One reverse pass, as in `close_implied_to`: re-deciding after each close
    // walks the stack once per closed node.
    let mut close_count = 0usize;
    let mut walked = 0usize;
    for node in self.stack.iter().rev() {
      match node.tag_id {
        Some(id) if closeable[id as usize] => {
          walked += 1;
          close_count = walked;
        }
        // Content left open inside a cell (`<td><p>text` with no `</p>`, or an
        // unknown custom element) sits above the closeable element and closes
        // with it; stopping here would leave the new row nested in the old cell.
        Some(TAG_TABLE | TAG_TEMPLATE | TAG_CAPTION) => break,
        _ => walked += 1,
      }
    }
    for _ in 0..close_count {
      self.close_node();
    }
  }

  /// Close the nearest select-related `target_id`. Option/optgroup scans stop
  /// at their owning `<select>`; a select scan includes the select itself. This
  /// only runs for recovery tags, leaving the common path as one table lookup.
  fn close_select_to(&mut self, target_id: u8) -> bool {
    if self.overflow_same_name_depth > 0 {
      if let Some(id) = self.overflow_tag_id {
        if id == target_id {
          self.clear_overflow();
          return true;
        }
        if (id == TAG_SELECT && target_id != TAG_SELECT) || id == TAG_TEMPLATE {
          return false;
        }
      }
      self.clear_overflow();
    }
    let mut target_index = None;
    for i in (0..self.stack.len()).rev() {
      match self.stack[i].tag_id {
        Some(id) if id == target_id => {
          target_index = Some(i);
          break;
        }
        Some(TAG_SELECT) if target_id != TAG_SELECT => break,
        Some(TAG_TEMPLATE) => break,
        _ => {}
      }
    }
    if let Some(index) = target_index {
      while self.stack.len() > index {
        self.close_node();
      }
      true
    } else {
      false
    }
  }

  fn parser_tag_depth(&self, tag_id: u8) -> usize {
    self.depth_map[tag_id as usize] as usize + usize::from(self.overflow_tag_id == Some(tag_id))
  }

  fn parser_last_tag_id(&self) -> Option<u8> {
    self
      .overflow_tag_id
      .or_else(|| self.stack.last().and_then(|node| node.tag_id))
  }

  fn pop_parser_top(&mut self) {
    if self.overflow_same_name_depth > 0 {
      self.clear_overflow();
    } else {
      self.close_node();
    }
  }

  pub(crate) fn process_opening_tag(
    &mut self,
    tag_name: &str,
    tag_id: Option<u8>,
    is_builtin: bool,
    html_chunk: &str,
    position: usize,
  ) -> OpeningTagResult {
    let tag_handler = tag_id.and_then(get_tag_handler);
    // A custom name is owned by the node and by any suspended scan, so it is
    // charged; the `#cdata-section` pseudo-tag is a literal, not document bytes.
    let mut budget = AttrBudget::new(self.options.node_byte_limit());
    if !is_builtin && tag_name.as_bytes().first() != Some(&b'#') {
      budget.charge(tag_name.len());
    }
    // Read after the mask: the other order costs every start tag a spill.
    let attr_mask = self.attr_mask(tag_handler);
    let self_closing = self.tag_is_self_closing(tag_name, tag_id, is_builtin, tag_handler);
    let scan = process_tag_attributes(
      html_chunk,
      position,
      self_closing,
      attr_mask,
      budget,
      &mut self.attr_scratch,
    );

    if !scan.complete {
      // Park what the scan retained, never the raw tag, so the caller consumes
      // these bytes instead of buffering them.
      self.pending_start = Some(Box::new(PendingStartTag {
        custom_name: (!is_builtin).then(|| tag_name.to_string()),
        tag_id,
        is_builtin,
        self_closing,
        carry: scan.carry.expect("an incomplete scan carries its state"),
        attrs: std::mem::take(&mut self.attr_scratch),
      }));
      return OpeningTagResult {
        complete: false,
        new_position: position,
        self_closing: false,
        skip: false,
      };
    }

    self.apply_opening_tag(
      tag_name,
      tag_id,
      tag_handler,
      is_builtin,
      scan.new_position,
      scan.self_closing,
      scan.overflow,
    )
  }

  /// Whether a start tag of this element has no content. An `isSelfClosing`
  /// override decides; without one the handler does, aliases included.
  #[inline(always)]
  pub(super) fn tag_is_self_closing(
    &self,
    tag_name: &str,
    tag_id: Option<u8>,
    is_builtin: bool,
    tag_handler: Option<&crate::types::TagHandler>,
  ) -> bool {
    let self_closing = tag_handler.is_some_and(|handler| handler.is_self_closing);
    if self.has_tag_overrides() {
      self.overridden_self_closing(tag_name, tag_id, is_builtin, self_closing)
    } else {
      self_closing
    }
  }

  /// The override branch of `tag_is_self_closing`, kept out of line so the
  /// no-override path stays one field test at every start-tag call site. A
  /// built-in name is looked up by id: the source spelling can be `<BR>`, and
  /// the id of an aliased custom name would find the target's override instead.
  #[cold]
  #[inline(never)]
  fn overridden_self_closing(
    &self,
    tag_name: &str,
    tag_id: Option<u8>,
    is_builtin: bool,
    handler_value: bool,
  ) -> bool {
    let Some(overrides) = self
      .options
      .plugins
      .as_ref()
      .and_then(|plugins| plugins.tag_overrides.as_ref())
    else {
      return handler_value;
    };
    let tag_override = match tag_id.filter(|_| is_builtin) {
      Some(id) => Self::override_by_id(Some(overrides), self.override_idx.as_deref(), id),
      None => overrides
        .iter()
        .find(|(name, _)| name == tag_name)
        .map(|(_, config)| config),
    };
    tag_override
      .and_then(|config| config.is_self_closing)
      .unwrap_or(handler_value)
  }

  /// Only a void handler skips the depth-limit recovery. An override that makes
  /// any other tag void needs no skip, and one that reopens this tag needs it.
  #[cold]
  fn end_tag_is_void(&self, tag_name: &str, tag_id: Option<u8>, is_builtin: bool) -> bool {
    let tag_handler = tag_id.and_then(get_tag_handler);
    tag_handler.is_some_and(|handler| handler.is_self_closing)
      && self.tag_is_self_closing(tag_name, tag_id, is_builtin, tag_handler)
  }

  /// The attributes this tag's handler asks for, or all of them when a plugin
  /// reads attributes the handlers do not.
  #[inline]
  pub(crate) fn attr_mask(&self, tag_handler: Option<&crate::types::TagHandler>) -> u16 {
    // `attr_extra_mask` is `ATTR_ALL` when every attribute is wanted, and that
    // absorbs the handler's bits, so no branch is needed here.
    tag_handler.map_or(ATTR_NONE, |h| h.wanted_attrs) | self.attr_extra_mask()
  }

  /// The first `<base href>` replaces `origin` when it resolves to an HTTP(S)
  /// URL. A `<base>` inside a link is ignored: the link's open and close must
  /// resolve alike. Out of line: it runs at most once per document.
  #[cold]
  #[inline(never)]
  fn capture_base_href(&mut self) {
    // At MAX_ELEMENT_DEPTH the element is flattened, and so is everything below it.
    if self.base_href != BaseHref::Unseen
      || self.depth_map[TAG_A as usize] != 0
      || self.depth_map[TAG_TEMPLATE as usize] != 0
      || self.stack.len() >= MAX_ELEMENT_DEPTH
    {
      return;
    }
    let Some(href) = self.attr_scratch.get_bit(ATTR_HREF) else {
      return;
    };
    self.base_href = BaseHref::Seen;
    if let Some((base, resolve_fragments)) =
      resolve_base_href(href, self.options.origin.as_deref(), self.clean_urls)
    {
      if resolve_fragments {
        self.base_href = BaseHref::RedirectsFragments;
      }
      self.options.origin = Some(base);
    }
  }

  /// Overflow checks for an opening tag, run only when a same-name or depth
  /// overflow is possible. `Some` is the result of an element that was consumed.
  #[cold]
  #[inline(never)]
  #[allow(clippy::too_many_arguments)]
  fn apply_overflow_tail(
    &mut self,
    tag_name: &str,
    tag_id: Option<u8>,
    is_builtin: bool,
    tag_handler: Option<&'static crate::types::TagHandler>,
    self_closing: bool,
    new_position: usize,
    deep: bool,
  ) -> Option<OpeningTagResult> {
    let in_overflow = !self_closing && (self.overflow_same_name_depth > 0 || deep);
    let overflow_plugin_mode = if in_overflow {
      self.overflow_plugin_mode(
        tag_name,
        tag_id,
        is_builtin,
        &self.attr_scratch,
        tag_handler,
      )
    } else {
      0
    };
    if in_overflow && (tag_id == Some(TAG_TEMPLATE) || overflow_plugin_mode == 1) {
      self.enter_opaque_overflow(tag_name, tag_handler);
      return Some(OpeningTagResult {
        complete: true,
        new_position,
        self_closing: false,
        skip: true,
      });
    }

    if self.overflow_same_name_depth > 0 && !self_closing {
      if self.matches_overflow_tag(tag_name, tag_id, is_builtin) {
        self.overflow_same_name_depth = self.overflow_same_name_depth.saturating_add(1);
      } else if tag_handler.is_some_and(|handler| handler.is_non_nesting) {
        self.overflow_raw_name = Some(tag_name.to_string());
        self.overflow_raw_excludes_text =
          tag_handler.is_some_and(|handler| handler.excludes_text_nodes);
      }
      return Some(OpeningTagResult {
        complete: true,
        new_position,
        self_closing: false,
        skip: true,
      });
    }

    if !self_closing && deep {
      self.enter_overflow(
        tag_name,
        tag_id,
        is_builtin,
        tag_handler,
        overflow_plugin_mode == 2,
      );
      return Some(OpeningTagResult {
        complete: true,
        new_position,
        self_closing: false,
        skip: true,
      });
    }
    None
  }

  /// Open an element whose attributes are already scanned into `attr_scratch`:
  /// tree recovery, overflow handling and node creation.
  // The arguments are kept separate: packing the flags into a struct measured
  // slower, so the lint is allowed here.
  #[allow(clippy::too_many_arguments)]
  pub(crate) fn apply_opening_tag(
    &mut self,
    tag_name: &str,
    tag_id: Option<u8>,
    tag_handler: Option<&'static crate::types::TagHandler>,
    is_builtin: bool,
    new_position: usize,
    self_closing: bool,
    overflow: bool,
  ) -> OpeningTagResult {
    // A retained attribute outgrew `max_node_bytes`. Drop the tag whole, as an
    // over-cap tag always has; the children it would have wrapped still parse.
    if overflow {
      self.truncated = true;
      self.attr_scratch.clear();
      return OpeningTagResult {
        complete: true,
        new_position,
        self_closing: false,
        skip: true,
      };
    }

    if self.overflow_opaque_depth > 0 {
      if !self_closing && self.matches_opaque_tag(tag_name) {
        self.overflow_opaque_depth = self.overflow_opaque_depth.saturating_add(1);
      } else if !self_closing && tag_handler.is_some_and(|handler| handler.is_non_nesting) {
        self.overflow_raw_name = Some(tag_name.to_string());
        self.overflow_raw_excludes_text =
          tag_handler.is_some_and(|handler| handler.excludes_text_nodes);
      }
      return OpeningTagResult {
        complete: true,
        new_position,
        self_closing,
        skip: true,
      };
    }

    // Browser recovery: a non-head start tag while <head> is still open means the
    // page never closed its head (no </head>/<body>). Auto-close head (and anything
    // wrongly opened inside it) so body content parses as flow content with normal
    // block spacing instead of inheriting head's whitespace collapsing.
    if self.depth_map[TAG_HEAD as usize] > 0
      && self.overflow_same_name_depth == 0
      && self.depth_map[TAG_TEMPLATE as usize] == 0
      && !is_head_content_tag(tag_id)
    {
      while self
        .stack
        .last()
        .is_some_and(|n| n.tag_id != Some(TAG_HEAD))
      {
        self.close_node();
      }
      if self
        .stack
        .last()
        .is_some_and(|n| n.tag_id == Some(TAG_HEAD))
      {
        self.close_node();
      }
    }

    // Browser recovery: implied end tags (HTML §13.1.2.4 optional tags +
    // tree-construction). Common malformed-but-valid markup omits end tags
    // (`<p>a<p>b`, `<li>a<li>b`, `<td>a<td>b`, `<dt>t<dd>d`); auto-close the
    // open element so the new sibling is not wrongly nested. Runs after the
    // tag is confirmed complete (above) so a chunk-split start tag never
    // mutates parser state or emits a premature close.
    if let Some(id) = tag_id
      && needs_implied_end_recovery(id)
    {
      match id {
        // In the "in select" insertion mode a nested <select> acts as the end
        // of the open select; the incoming start tag itself is ignored.
        TAG_SELECT if self.parser_tag_depth(TAG_SELECT) > 0 => {
          if self.close_select_to(TAG_SELECT) {
            return OpeningTagResult {
              complete: true,
              new_position,
              self_closing: false,
              skip: true,
            };
          }
        }
        TAG_OPTION => {
          if self.parser_tag_depth(TAG_SELECT) > 0 {
            self.close_select_to(TAG_OPTION);
          } else if self.parser_last_tag_id() == Some(TAG_OPTION) {
            self.pop_parser_top();
          }
        }
        TAG_OPTGROUP if self.parser_tag_depth(TAG_SELECT) > 0 => {
          self.close_select_to(TAG_OPTION);
          self.close_select_to(TAG_OPTGROUP);
        }
        // A nested <a> closes the open one (anchors cannot nest), so the
        // markdown is two adjacent links rather than invalid nested `[..]`.
        TAG_A if self.parser_tag_depth(TAG_A) > 0 => {
          self.close_implied_to(&TARGET_A, &A_SCOPE_BOUNDARY);
        }
        TAG_TD | TAG_TH | TAG_TR | TAG_THEAD | TAG_TBODY | TAG_TFOOT
          if self.parser_tag_depth(TAG_TABLE) > 0 =>
        {
          match id {
            TAG_TD | TAG_TH
              if self.parser_tag_depth(TAG_TD) > 0 || self.parser_tag_depth(TAG_TH) > 0 =>
            {
              self.close_implied_to(&TARGET_CELL, &CELL_SCOPE_BOUNDARY);
            }
            TAG_TR if self.parser_tag_depth(TAG_TR) > 0 => {
              self.close_table_context(&ROW_CLOSEABLE);
            }
            TAG_THEAD | TAG_TBODY | TAG_TFOOT => {
              self.close_table_context(&SECTION_CLOSEABLE);
            }
            _ => {}
          }
        }
        TAG_A | TAG_TD | TAG_TH | TAG_TR | TAG_THEAD | TAG_TBODY | TAG_TFOOT | TAG_OPTGROUP
        | TAG_SELECT => {}
        _ => {
          if self.parser_tag_depth(TAG_P) > 0 {
            debug_assert!(closes_p(id));
            self.close_implied_to(&TARGET_P, &P_SCOPE_BOUNDARY);
          }
          match id {
            // A heading start closes an open heading (they cannot nest); only
            // when one is the current node, matching the spec's "if the current
            // node is an h1–h6 element, pop it" step.
            TAG_H1 | TAG_H2 | TAG_H3 | TAG_H4 | TAG_H5 | TAG_H6
              if self.parser_last_tag_id().is_some_and(|id| {
                matches!(id, TAG_H1 | TAG_H2 | TAG_H3 | TAG_H4 | TAG_H5 | TAG_H6)
              }) =>
            {
              self.pop_parser_top();
            }
            TAG_LI if self.parser_tag_depth(TAG_LI) > 0 => {
              self.close_implied_to(&TARGET_LI, &LI_SCOPE_BOUNDARY);
            }
            TAG_DT | TAG_DD
              if self.parser_tag_depth(TAG_DT) > 0 || self.parser_tag_depth(TAG_DD) > 0 =>
            {
              self.close_implied_to(&TARGET_DT_DD, &DL_SCOPE_BOUNDARY);
            }
            _ => {}
          }
        }
      }
    }

    // Read once: the stack is not resized between here and the node push.
    let deep = self.stack.len() >= MAX_ELEMENT_DEPTH;
    // Same-name and depth overflow are rare: one test keeps them off the common path.
    if (self.overflow_same_name_depth > 0 || deep)
      && let Some(result) = self.apply_overflow_tail(
        tag_name,
        tag_id,
        is_builtin,
        tag_handler,
        self_closing,
        new_position,
        deep,
      )
    {
      return result;
    }

    self.push_opening_tag(
      tag_name,
      tag_id,
      tag_handler,
      is_builtin,
      new_position,
      self_closing,
    )
  }

  // Replayed events already have balanced boundaries. Only the source parser
  // should run implied end tag recovery against the open element stack.
  pub(super) fn push_opening_tag(
    &mut self,
    tag_name: &str,
    tag_id: Option<u8>,
    tag_handler: Option<&'static crate::types::TagHandler>,
    is_builtin: bool,
    new_position: usize,
    self_closing: bool,
  ) -> OpeningTagResult {
    if let Some(id) = tag_id {
      debug_assert!(
        (id as usize) < MAX_TAG_ID,
        "tag_id {id} exceeds MAX_TAG_ID {MAX_TAG_ID}"
      );
      if (id as usize) < MAX_TAG_ID {
        self.depth_map[id as usize] = self.depth_map[id as usize].saturating_add(1);
      }
      self.refresh_raw_html_block(id);
      if id == TAG_PRE {
        self.in_pre = true;
      }
      // Captured before filtering, so an excluded <head> still sets the base.
      if id == TAG_BASE {
        self.capture_base_href();
      }
    }
    self.depth += 1;

    // The parent is the top node, so its walk index is the one `stack.last()` gave.
    let parent = self.stack.len().checked_sub(1);
    let current_walk_index = parent.map_or(0, |p| self.stack[p].current_walk_index);
    let (mut h_inline, h_excludes, h_non_nesting, h_collapses, h_spacing) =
      if let Some(h) = tag_handler {
        (
          h.is_inline,
          h.excludes_text_nodes,
          h.is_non_nesting,
          h.collapses_inner_white_space,
          h.spacing,
        )
      } else if tag_id.is_none() {
        // Truly unknown tag (not in dictionary, no override): treat as inline
        // with zero spacing so it doesn't fragment the surrounding paragraph.
        // `<p>before <ex>foo</ex> after</p>` becomes `before foo after`. Users
        // opt custom elements into block semantics via `tagOverrides`.
        (true, false, false, false, Some(NO_SPACING))
      } else {
        // Built-in tag without a dedicated handler (e.g. caption, span fallback):
        // keep previous block-default behaviour.
        (false, false, false, false, None)
      };
    if self.has_tag_overrides()
      && let Some(is_inline) = self
        .options
        .plugins
        .as_ref()
        .and_then(|plugins| plugins.tag_overrides.as_ref())
        .and_then(|overrides| {
          let override_name = tag_id
            .filter(|_| is_builtin)
            .map_or(tag_name, |id| TAG_NAMES[id as usize]);
          overrides.iter().find(|(name, _)| name == override_name)
        })
        .and_then(|(_, config)| config.is_inline)
    {
      h_inline = is_inline;
    }

    // Filled in place: a built-then-moved node stalls store forwarding.
    let idx = self.stack.len();
    let parent_hidden = self.has_plugins()
      && self.has_tailwind()
      && parent
        .and_then(|p| self.stack[p].tailwind())
        .is_some_and(|tw| tw.hidden);
    let tag = self.stack.push_slot();
    std::mem::swap(&mut tag.attributes, &mut self.attr_scratch);
    tag.reset_extras(is_builtin, tag_name);
    tag.tag_id = tag_id;
    tag.depth = self.depth;
    tag.index = current_walk_index;
    tag.current_walk_index = 0;
    tag.child_text_node_index = 0;
    tag.contains_whitespace = false;
    tag.excluded_from_markdown = false;
    tag.enter_skipped = false;
    tag.is_inline = h_inline;
    tag.excludes_text_nodes = h_excludes;
    tag.is_non_nesting = h_non_nesting;
    tag.collapses_inner_white_space = h_collapses;
    tag.spacing = h_spacing;

    #[cfg(feature = "grouped")]
    if !MARKDOWN_ONLY_EDGE
      && self.groups.as_ref().is_some_and(|g| g.accepts(tag_id))
      && self.group_open(self_closing)
    {
      return OpeningTagResult {
        complete: true,
        new_position,
        self_closing,
        skip: false,
      };
    }
    #[cfg(feature = "grouped")]
    let tag = &mut self.stack[idx];
    let mut skip_node = false;
    let mut filter_excluded = false;
    let in_template = self.depth_map[TAG_TEMPLATE as usize] > 0;

    if !super::MARKDOWN_ONLY_EDGE && self.has_plugins {
      if self.has_tailwind {
        if let Some(class_attr) = tag.attributes.get_bit(ATTR_CLASS) {
          let (mut prefix, mut suffix, hidden) = process_tailwind_classes(class_attr);
          if plain_text!(self) {
            prefix = None;
            suffix = None;
          }
          let hidden = hidden || parent_hidden;
          if prefix.is_some() || suffix.is_some() || hidden {
            tag.set_tailwind(TailwindData {
              prefix,
              suffix,
              hidden,
            });
            if hidden {
              skip_node = true;
            }
          }
        } else if parent_hidden {
          tag.set_tailwind(TailwindData {
            prefix: None,
            suffix: None,
            hidden: true,
          });
          skip_node = true;
        }
      }

      if self.has_filter {
        // Hidden and exclude-matched elements both drop their whole subtree, so
        // one marker covers both: a descendant costs an Option check instead of
        // rescanning every ancestor against every selector.
        if self.hidden_since_depth.is_some() {
          skip_node = true;
          filter_excluded = true;
        } else if is_hidden(tag)
          || match (&self.filter_exclude_tags, tag.tag_id) {
            (Some(table), Some(id)) if tag.custom_name().is_none() => table >> id & 1 == 1,
            _ => self
              .filter_exclude_parsed
              .iter()
              .any(|(_, parsed)| matches_selector_list(tag, parsed)),
          }
        {
          skip_node = true;
          filter_excluded = true;
          self.hidden_since_depth = Some(self.depth);
        }
        if !skip_node && !self.filter_include_parsed.is_empty() {
          // Inclusion is inherited the same way, but only when
          // `process_children` keeps the matched element's subtree.
          let mut match_found =
            self.filter_process_children && self.filter_included_since_depth.is_some();
          if !match_found
            && self
              .filter_include_parsed
              .iter()
              .any(|(_, parsed)| matches_selector_list(tag, parsed))
          {
            match_found = true;
            if self.filter_included_since_depth.is_none() {
              self.filter_included_since_depth = Some(self.depth);
            }
          }
          if !match_found {
            skip_node = true;
            filter_excluded = true;
          }
        }
      }

      if self.has_isolate_main && !in_template {
        let is_main = tag_id == Some(TAG_MAIN);
        if !self.isolate_main_found && is_main && self.depth <= 50 {
          self.isolate_main_found = true;
        }
        if self.isolate_main_found {
          if self.isolate_main_closed {
            skip_node = true;
          }
        } else {
          let is_header = tag_id.is_some_and(|id| (TAG_H1..=TAG_H6).contains(&id));
          if self.isolate_first_header_depth.is_none()
            && is_header
            && self.depth_map[TAG_HEADER as usize] == 0
          {
            self.isolate_first_header_depth = Some(self.depth);
          }
          if let Some(header_depth) = self.isolate_first_header_depth
            && !self.isolate_after_footer
            && tag_id == Some(TAG_FOOTER)
            && self.depth.saturating_sub(header_depth) <= 5
          {
            self.isolate_after_footer = true;
            skip_node = true;
          }
          if self.isolate_first_header_depth.is_none() {
            if tag_id != Some(TAG_HEAD) && self.depth_map[TAG_HEAD as usize] == 0 {
              skip_node = true;
            }
          } else if self.isolate_after_footer {
            skip_node = true;
          }
        }
      }

      if self.has_frontmatter && !in_template {
        if tag_id == Some(TAG_HEAD) {
          self.frontmatter_in_head = true;
        } else if self.frontmatter_in_head && tag_id == Some(TAG_META) {
          let name = tag
            .attributes
            .get_bit(ATTR_NAME)
            .or_else(|| tag.attributes.get_bit(ATTR_PROPERTY));
          let content = tag.attributes.get_bit(ATTR_CONTENT);
          // An empty `content` carries no value; `key: ` would read as null.
          if let (Some(n), Some(c)) = (name, content.filter(|c| !c.is_empty())) {
            let is_allowed = match n {
              "description"
              | "keywords"
              | "author"
              | "date"
              | "og:title"
              | "og:description"
              | "twitter:title"
              | "twitter:description" => true,
              _ => self
                .options
                .plugins
                .as_ref()
                .and_then(|p| p.frontmatter.as_ref())
                .and_then(|f| f.meta_fields.as_ref())
                .is_some_and(|allowed| allowed.iter().any(|a| a == n)),
            };
            if is_allowed {
              if let Some(entry) = self.frontmatter_meta.iter_mut().find(|(k, _)| k == n) {
                c.clone_into(&mut entry.1);
              } else {
                self.frontmatter_meta.push((n.to_string(), c.to_string()));
              }
            }
          }
        }
      }
    }

    let excluded_from_markdown = in_template
      || filter_excluded
      || (skip_node
        && (super::MARKDOWN_ONLY_EDGE || !self.has_isolate_main || self.isolate_main_found));
    tag.excluded_from_markdown = excluded_from_markdown;
    tag.enter_skipped = skip_node;

    // Read from the locals that were stored into the node, not back from it.
    if h_collapses && !excluded_from_markdown {
      if tag_id == Some(TAG_SPAN) {
        self.collapse_span_depth = self.collapse_span_depth.saturating_add(1);
      } else {
        self.collapse_non_span_depth = self.collapse_non_span_depth.saturating_add(1);
      }
    }

    if !h_inline {
      self.first_block_parent_index = Some(idx);
      self.block_parent_indices.push(idx);
    }

    match tag_id {
      Some(list @ (TAG_UL | TAG_OL)) => {
        let ordered = list == TAG_OL;
        if ordered {
          self.ordered_starts.push(
            tag
              .attributes
              .get_bit(ATTR_START)
              .and_then(|value| super::output::parse_bounded_u32(value, MAX_ORDERED_START)),
          );
        }
        // A skipped node writes nothing and takes no part, as its events take
        // none in the JS engine. Lists are blocks unless an override makes one
        // inline; an inline list still holds a frame for its item count.
        let tracked = !self.stack[idx].is_inline || self.has_tag_overrides();
        self.push_list_frame(ordered, skip_node, tracked);
      }
      // An item's position counts only the items before it: a script, template
      // or stray text ahead of it must not renumber it or make it a later item.
      Some(TAG_LI) => {
        if let Some(p) = parent
          && matches!(self.stack[p].tag_id, Some(TAG_OL | TAG_UL))
          && let Some(frame) = self.list_frames.last_mut()
        {
          self.stack[idx].index = frame.item_count;
          frame.item_count += 1;
        }
      }
      _ => {}
    }

    if let Some(p) = parent {
      self.stack[p].current_walk_index += 1;
    }

    // Extraction
    if !self.extraction_parsed_selectors.is_empty()
      && let Some(element) = self.stack.last()
    {
      let stack_depth = self.stack.len();
      for (selector, parsed) in &self.extraction_parsed_selectors {
        if matches_selector_list(element, parsed) {
          let attrs: Vec<(String, String)> = element
            .attributes
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
          self.extraction_tracked.push(TrackedExtraction {
            selector: selector.clone(),
            stack_depth,
            text_content: String::new(),
            tag_name: element.name().to_string(),
            attributes: attrs,
          });
        }
      }
    }

    // Inline emit (no callback!)
    if !skip_node {
      // Every fast path needs Markdown or Text, so HTML tests once here. Text
      // takes the simple tags and items only; links stay Markdown.
      if self.is_markdown() {
        if self.element_fast_path_ok(tag_id) {
          self.emit_enter_simple::<false>(false);
        } else if self.link_fast_path_ok(tag_id) {
          self.emit_enter_simple::<false>(true);
        } else if tag_id == Some(TAG_LI) && self.li_fast_path_ok() {
          self.emit_enter_simple::<true>(false);
        } else if tag_id.is_none() && self.custom_element_fast_path_ok() {
          self.emit_enter_simple::<false>(false);
        } else {
          self.emit_enter_element();
        }
      } else if plain_text!(self) {
        if self.text_element_fast_path_ok(tag_id) {
          self.emit_enter_simple::<false>(false);
        } else if tag_id == Some(TAG_LI) && self.li_simple_state_ok() {
          self.emit_enter_simple::<true>(false);
        } else if tag_id.is_none() && self.custom_element_fast_path_ok() {
          self.emit_enter_simple::<false>(false);
        } else {
          self.emit_enter_element();
        }
      } else {
        self.emit_enter_element();
      }
    }

    // After the LI prefix is emitted, push this LI's marker-width worth of
    // spaces to list_indent so subsequent continuation content (code blocks,
    // paragraphs, nested blocks) lands in the correct content column. The
    // width depends on the marker: "- " = 2, "N. " = digits(N) + 2.
    // Push for every LI open so close_node can pop unconditionally; width 0
    // when skipped or in a table cell keeps the stack balanced without
    // affecting the indent string.
    if tag_id == Some(TAG_LI)
      && let Some(li) = self.stack.last()
    {
      let excluded = li.excluded_from_markdown;
      let width: usize = if !skip_node && !self.in_table_cell() && !plain_text!(self) {
        let stack_len = self.stack.len();
        let parent_is_ordered = stack_len >= 2 && self.stack[stack_len - 2].tag_id == Some(TAG_OL);
        if parent_is_ordered {
          // Must match the marker actually written, `start` included, or the
          // item's continuation content drifts out of it.
          let n = self.ordered_item_number(li.index as usize).max(1);
          // n >= 1 so ilog10 never panics; +1 converts floor(log10) to digit count.
          let digits = (n.ilog10() + 1) as usize;
          digits + 2
        } else {
          2
        }
      } else {
        0
      };
      self
        .list_indent_widths
        .push(u8::try_from(width).unwrap_or(u8::MAX));
      for _ in 0..width {
        self.list_indent.push(' ');
      }
      if width != 0 && !excluded {
        if self.has_tag_overrides() {
          self.note_item_with_overrides();
        } else {
          let selected = self
            .last_tracked_list_frame_mut()
            .map(|frame| {
              // The list's own character is what its items wrote.
              frame.written = frame.selected;
              frame.selected
            })
            .unwrap_or(0);
          self.last_item_marker = selected;
        }
      }
    }

    self.has_encoded_html_entity = false;

    if h_non_nesting && !self_closing {
      self.in_non_nesting = true;
      self.raw_text_body_read = false;
    }

    if !self_closing {
      self.just_closed_tag = false;
    }

    OpeningTagResult {
      complete: true,
      new_position,
      self_closing,
      skip: false,
    }
  }

  /// The general exit. It takes the retired node out of the stack, since
  /// `emit_exit_element` needs it owned, and puts it back afterwards.
  #[inline(always)]
  fn close_node_general_exit(&mut self) {
    let node = self.stack.take_retired();
    self.emit_exit_element(&node);
    self.stack.restore_retired(node);
  }

  pub(crate) fn close_node(&mut self) {
    if self.stack.is_empty() {
      return;
    }

    #[cfg(feature = "grouped")]
    if !MARKDOWN_ONLY_EDGE && self.groups.is_some() && self.group_close() {
      return;
    }
    let popping_index = self.stack.len() - 1;
    // Guard already checked above, but avoid panic on edge cases
    if !self.stack.retire() {
      return;
    }
    let (
      node_depth,
      node_tag_id,
      node_collapses,
      node_excluded,
      node_enter_skipped,
      node_child_text_index,
    ) = {
      let node = self.stack.retired();
      (
        node.depth,
        node.tag_id,
        node.collapses_inner_white_space,
        node.excluded_from_markdown,
        node.enter_skipped,
        node.child_text_node_index,
      )
    };
    #[cfg(debug_assertions)]
    let node_is_inline = self.stack.retired().is_inline;

    // Each marker holds the shallowest open match, so only its own close clears it.
    if self.hidden_since_depth == Some(node_depth) {
      self.hidden_since_depth = None;
    }
    if self.filter_included_since_depth == Some(node_depth) {
      self.filter_included_since_depth = None;
    }

    if self.first_block_parent_index == Some(popping_index) {
      self.block_parent_indices.pop();
      self.first_block_parent_index = self
        .block_parent_indices
        .last()
        .copied()
        .or(if self.stack.is_empty() { None } else { Some(0) });
    }

    if node_collapses && !node_excluded {
      if node_tag_id == Some(TAG_SPAN) {
        self.collapse_span_depth = self.collapse_span_depth.saturating_sub(1);
      } else {
        self.collapse_non_span_depth = self.collapse_non_span_depth.saturating_sub(1);
      }
    }

    // One flag for the plugin-only tail: a page without these plugins pays one test.
    if self.close_plugin_work() {
      // Extraction finalize. Runs after `retire`, so the depth is one above the stack.
      if self.has_extraction() && !self.extraction_tracked.is_empty() {
        let current_depth = self.stack.len() + 1;
        if let Some(first) = self
          .extraction_tracked
          .iter()
          .position(|tracked| tracked.stack_depth == current_depth)
        {
          let extraction_results = &mut self.extraction_results;
          for tracked in self.extraction_tracked.drain(first..) {
            extraction_results.push(ExtractedElement {
              selector: tracked.selector,
              tag_name: tracked.tag_name,
              text_content: tracked.text_content.trim().to_string(),
              attributes: tracked.attributes,
            });
          }
        }
      }

      if self.has_isolate_main()
        && node_tag_id == Some(TAG_MAIN)
        && !node_excluded
        && self.isolate_main_found
        && !self.isolate_main_closed
      {
        self.isolate_main_closed = true;
      }

      // Frontmatter generation on HEAD close
      if self.has_frontmatter()
        && node_tag_id == Some(TAG_HEAD)
        && !node_excluded
        && self.frontmatter_in_head
      {
        self.frontmatter_in_head = false;
        self.generate_frontmatter_yaml();
      }
    }

    // Special: empty links — synthesize text from title/aria-label
    if node_tag_id == Some(TAG_A)
      && node_child_text_index == 0
      && !node_excluded
      && !node_enter_skipped
    {
      let prefix = self
        .stack
        .retired()
        .attributes
        .get_bit(ATTR_TITLE)
        .or_else(|| self.stack.retired().attributes.get_bit(ATTR_ARIA_LABEL))
        .map(ToString::to_string)
        .unwrap_or_default();
      if !prefix.is_empty() {
        let mut modified_node = self.stack.take_retired();
        modified_node.child_text_node_index = 1;
        let text_depth = node_depth + 1;
        self.stack.push(modified_node);
        // Emit synthetic text
        self.emit_text(&prefix, false, text_depth, 0);
        for prev in self.stack.iter_mut() {
          prev.child_text_node_index += 1;
        }
        let Some(modified_node2) = self.stack.pop() else {
          return;
        };
        // Emit exit
        self.emit_exit_element(&modified_node2);
        self.stack.restore_retired(modified_node2);
        self.stack.release_retired();
        if let Some(id) = node_tag_id {
          debug_assert!(
            (id as usize) < MAX_TAG_ID,
            "tag_id {id} exceeds MAX_TAG_ID {MAX_TAG_ID}"
          );
          if (id as usize) < MAX_TAG_ID {
            self.depth_map[id as usize] = self.depth_map[id as usize].saturating_sub(1);
          }
          self.refresh_raw_html_block(id);
          self.update_in_pre_on_close(id);
        }
        self.depth -= 1;
        self.has_encoded_html_entity = false;
        self.just_closed_tag = true;
        self.in_non_nesting = self.stack.last().is_some_and(|n| n.is_non_nesting);
        return;
      }
    }

    // The general exit needs the node owned; the fast ones read it in place.
    // Same split as the enter: Markdown takes every simple path, Text the
    // simple tags and items, and HTML none.
    if self.is_markdown() {
      if self.element_fast_path_ok(node_tag_id) {
        self.emit_exit_simple::<false>(false);
      } else if self.link_fast_path_ok(node_tag_id) {
        self.emit_exit_simple::<false>(true);
      } else if node_tag_id == Some(TAG_LI)
        && !node_excluded
        // A skipped item keeps the general exit, which clears the heading break
        // even though no output was written for it.
        && !node_enter_skipped
        && self.li_fast_path_ok()
      {
        self.emit_exit_simple::<true>(false);
      } else if self.simple_exit_ok(node_tag_id) {
        self.emit_exit_simple::<false>(false);
      } else {
        self.close_node_general_exit();
      }
    } else if plain_text!(self) {
      if self.text_element_fast_path_ok(node_tag_id) {
        self.emit_exit_simple::<false>(false);
      } else if node_tag_id == Some(TAG_LI)
        && !node_excluded
        && !node_enter_skipped
        && self.li_simple_state_ok()
      {
        self.emit_exit_simple::<true>(false);
      } else if self.simple_exit_ok(node_tag_id) {
        self.emit_exit_simple::<false>(false);
      } else {
        self.close_node_general_exit();
      }
    } else {
      self.close_node_general_exit();
    }
    self.stack.release_retired();

    if let Some(id) = node_tag_id {
      debug_assert!(
        (id as usize) < MAX_TAG_ID,
        "tag_id {id} exceeds MAX_TAG_ID {MAX_TAG_ID}"
      );
      if (id as usize) < MAX_TAG_ID {
        self.depth_map[id as usize] = self.depth_map[id as usize].saturating_sub(1);
      }
    }

    self.in_non_nesting = self.stack.last().is_some_and(|n| n.is_non_nesting);
    self.depth -= 1;
    self.has_encoded_html_entity = false;
    self.just_closed_tag = true;

    // The retired slot still holds the node: exits read it in place or put it
    // back, so the tail reads `is_inline` there instead of carrying it across
    // the exit.
    #[cfg(debug_assertions)]
    debug_assert_eq!(self.stack.retired().is_inline, node_is_inline);
    if let Some(id) = node_tag_id {
      self.close_tail(id);
    }
  }

  /// Close work past the depth count, for the tags `CLOSE_TAIL_TAG` names.
  #[inline(always)]
  fn close_tail(&mut self, id: u8) {
    use super::output::{
      CLOSE_BLOCKQUOTE, CLOSE_LI, CLOSE_OL, CLOSE_PRE, CLOSE_RAW_BLOCK, CLOSE_TAIL_TAG, CLOSE_UL,
    };
    match CLOSE_TAIL_TAG[id as usize] {
      CLOSE_RAW_BLOCK => self.refresh_raw_html_block(id),
      CLOSE_PRE => self.update_in_pre_on_close(id),
      CLOSE_OL => {
        self.ordered_starts.pop();
        self.close_list_frame();
      }
      CLOSE_UL => self.close_list_frame(),
      CLOSE_LI => {
        if let Some(w) = self.list_indent_widths.pop() {
          let new_len = self.list_indent.len().saturating_sub(w as usize);
          self.list_indent.truncate(new_len);
        }
      }
      // Each enclosing quote re-quotes whatever content is still unflushed when
      // it closes, so a deep nest closed within one chunk copied its content
      // once per level. Quote the settled lines now, as a chunk boundary here
      // would. A quote inside a list item is re-quoted frame by frame by the
      // flush too, so there it would only add work.
      CLOSE_BLOCKQUOTE => {
        if !self.stack.retired().is_inline || self.has_tag_overrides() {
          self.close_quoted_list_run();
        }
        if self
          .blockquotes
          .iter()
          .all(|frame| frame.list_indent.is_empty())
        {
          self.flush_settled_blockquote_lines();
        }
      }
      _ => {}
    }
  }

  // A short wrapper around the name match. As a call it saved seven registers
  // per end tag; WASM keeps the single copy for size.
  #[cfg_attr(not(target_arch = "wasm32"), inline(always))]
  pub(crate) fn process_closing_tag(
    &mut self,
    html_chunk: &str,
    position: usize,
  ) -> CloseTagResult {
    let mut i = position + 2;
    let tag_name_start = i;
    let bytes = html_chunk.as_bytes();
    let chunk_length = bytes.len();

    let mut tag_name_end = chunk_length;
    let mut quote = 0;
    let mut found_close = false;
    // Fast path for `</name>`; anything else takes the full tokenizer loop.
    let name_end = crate::scan::tag_name_end(bytes, i);
    if name_end < chunk_length && bytes[name_end] == GT_CHAR {
      tag_name_end = name_end;
      i = name_end;
      found_close = true;
    }
    while !found_close && i < chunk_length {
      let c = bytes[i];
      if tag_name_end == chunk_length && (is_whitespace(c) || c == SLASH_CHAR || c == GT_CHAR) {
        tag_name_end = i;
      }

      // End-tag attributes are a parse error, but the tokenizer still consumes
      // them. In particular, a `>` inside a quoted value does not complete the
      // token, which matters when the malformed tag spans stream chunks.
      if quote != 0 {
        if c == quote {
          quote = 0;
        }
      } else if tag_name_end != chunk_length && (c == QUOTE_CHAR || c == APOS_CHAR) {
        quote = c;
      } else if c == GT_CHAR {
        found_close = true;
        break;
      }
      i += 1;
    }

    if !found_close {
      return CloseTagResult {
        complete: false,
        new_position: position,
        // A builtin end tag is never measured; past the name, parse-error
        // attributes are payload.
        bounded_prefix: tag_name_end == chunk_length
          && chunk_length - tag_name_start <= MAX_BUILTIN_TAG_NAME,
        name_ended: tag_name_end != chunk_length,
      };
    }

    // Only the initial name participates in matching. Whitespace, a trailing
    // solidus, and parse-error attributes belong to the rest of the end tag.
    let tag_name_raw = &html_chunk[tag_name_start..tag_name_end];
    if !self.process_closing_tag_name(tag_name_raw) {
      return CloseTagResult {
        complete: false,
        new_position: position,
        // The whole tag is here, re-fed only so an implied end tag closes
        // first, and it carries whatever attributes it has.
        bounded_prefix: false,
        name_ended: false,
      };
    }
    CloseTagResult {
      complete: true,
      new_position: i + 1,
      bounded_prefix: false,
      name_ended: false,
    }
  }

  /// An end tag while a node cap recovery is open. Returns whether the
  /// recovery consumed it; otherwise it closes as usual.
  #[cold]
  #[inline(never)]
  fn close_tag_in_overflow(&mut self, name: &str, tag_id: Option<u8>, is_builtin: bool) -> bool {
    if self.overflow_opaque_depth > 0 {
      if self.overflow_raw_name.is_some() {
        let closes_opaque_root = self.matches_opaque_tag(name);
        self.overflow_raw_name = None;
        self.overflow_raw_excludes_text = false;
        if closes_opaque_root {
          self.clear_opaque_overflow();
        }
      } else if self.matches_opaque_tag(name) {
        self.overflow_opaque_depth -= 1;
        if self.overflow_opaque_depth == 0 {
          self.clear_opaque_overflow();
        }
      }
      self.just_closed_tag = true;
      return true;
    }

    if self.end_tag_is_void(name, tag_id, is_builtin) {
      self.just_closed_tag = true;
      return true;
    }
    if self.overflow_raw_name.is_some() {
      let closes_root = self.matches_overflow_tag(name, tag_id, is_builtin);
      self.overflow_raw_name = None;
      self.overflow_raw_excludes_text = false;
      if closes_root {
        self.clear_overflow();
      }
      self.just_closed_tag = true;
      return true;
    }
    if self.matches_overflow_tag(name, tag_id, is_builtin) {
      self.overflow_same_name_depth -= 1;
      if self.overflow_same_name_depth == 0 {
        self.clear_overflow();
      }
      self.just_closed_tag = true;
      return true;
    }
    if tag_id.is_some_and(|id| self.depth_map[id as usize] > 0) {
      self.clear_overflow();
      false
    } else {
      self.just_closed_tag = true;
      true
    }
  }

  pub(crate) fn process_closing_tag_name(&mut self, tag_name_raw: &str) -> bool {
    let builtin_tag_id = crate::consts::get_tag_id_ci_bytes(tag_name_raw.as_bytes());
    let tag_name: Cow<str> = if builtin_tag_id.is_some() {
      Cow::Borrowed(tag_name_raw)
    } else if tag_name_raw.bytes().any(|b| b.is_ascii_uppercase()) {
      Cow::Owned(tag_name_raw.to_ascii_lowercase())
    } else {
      Cow::Borrowed(tag_name_raw)
    };
    let mut name: &str = tag_name.as_ref();
    let mut tag_id = builtin_tag_id;
    let mut is_builtin = builtin_tag_id.is_some();
    let mut needs_name_match = !is_builtin;
    // Closing tag may target an aliased tag (e.g. </ex> where tagOverrides:
    // { ex: 'em' } opened a TAG_EM node). Resolve the alias here so the close
    // matches the open; an aliased built-in matches by its lowercase name.
    if self.has_tag_overrides() {
      // A built-in end tag must also find a node without a custom name, so
      // `</div>` cannot close an aliased `<blockquote>`.
      needs_name_match = true;
      // With no alias in any override, the lookup can only return `None`.
      if !self.override_fast_ok()
        && let Some(alias_tag_id) = self.alias_tag_id(name, builtin_tag_id)
      {
        if let Some(id) = builtin_tag_id {
          name = TAG_NAMES[id as usize];
        }
        tag_id = Some(alias_tag_id);
        is_builtin = false;
      }
    }

    if (self.overflow_opaque_depth > 0 || self.overflow_same_name_depth > 0)
      && self.close_tag_in_overflow(name, tag_id, is_builtin)
    {
      return true;
    }

    if let Some(curr) = self.stack.last()
      && curr.is_non_nesting
      && curr.tag_id != tag_id
    {
      return false;
    }

    // Non-built-in names must match the open node's custom name as well as its
    // resolved tag id. This keeps `</other>` from closing an unknown custom
    // element and keeps aliased `</ex>` from closing an unrelated built-in.
    // Both names are lowercase whenever a node carries one.
    let close_name: Option<&str> = (!is_builtin).then_some(name);
    let matches = |node: &ElementNode| -> bool {
      if node.tag_id != tag_id {
        return false;
      }
      if !needs_name_match {
        return true;
      }
      node.custom_name() == close_name
    };

    let mut matched = false;
    if let Some(top) = self.stack.last() {
      if matches(top) {
        matched = true;
        self.close_node();
      } else {
        let mut pop_count = 0;
        let mut found_match = false;
        for j in (0..self.stack.len()).rev() {
          // Template contents have their own tree-construction scope. An end
          // tag inside them cannot close an element in the outer document.
          if tag_id != Some(TAG_TEMPLATE) && self.stack[j].tag_id == Some(TAG_TEMPLATE) {
            break;
          }
          pop_count += 1;
          if matches(&self.stack[j]) {
            found_match = true;
            break;
          }
        }
        if found_match {
          matched = true;
          for _ in 0..pop_count {
            self.close_node();
          }
        }
      }
    }

    if !matched {
      // The ignored token does not create a semantic boundary between the
      // text nodes on either side. Avoid the output layer's conservative
      // separator for adjacent, independently flushed text nodes.
      self.last_node_is_inline = true;
    }
    // Keep the scanner's whitespace state aligned after consuming a tag token.
    self.just_closed_tag = true;
    true
  }

  /// Handle a CDATA section's inner content.
  ///
  /// CDATA is discarded by default (matching the HTML spec, where `<![CDATA[`
  /// outside foreign content is a bogus comment). Callers opt in by registering
  /// a `#cdata-section` entry in `tagOverrides`; the leading `#` makes the
  /// pseudo-tag impossible to collide with a real HTML element name. When an
  /// override exists the content is emitted as a synthetic `#cdata-section`
  /// element whose rendering follows the override (alias tag and/or
  /// enter/exit strings).
  pub(crate) fn process_cdata_section(&mut self, content: &str) {
    if !self.has_tag_overrides() {
      return;
    }
    let Some(tag_id) = self
      .options
      .plugins
      .as_ref()
      .and_then(|p| p.tag_overrides.as_ref())
      .and_then(|ovs| ovs.iter().find(|(k, _)| k == "#cdata-section"))
      .map(|(_, ov)| ov.alias_tag_id)
    else {
      return;
    };

    let result = self.process_opening_tag("#cdata-section", tag_id, false, ">", 0);
    if !result.complete {
      return;
    }
    if result.skip {
      if self.matches_overflow_tag("#cdata-section", tag_id, false) {
        self.clear_overflow();
      }
      return;
    }
    if result.self_closing {
      self.close_node();
      self.just_closed_tag = true;
      return;
    }

    if !content.is_empty() {
      let excluded = self
        .stack
        .last()
        .is_some_and(|n| n.excluded_from_markdown || n.excludes_text_nodes);
      if !excluded {
        let depth = self.depth;
        let index = self.stack.last().map_or(0, |n| n.current_walk_index);
        self.emit_text(content, false, depth, index as usize);
      }
      if let Some(parent) = self.stack.last_mut() {
        parent.current_walk_index += 1;
        parent.child_text_node_index += 1;
      }
    }
    self.close_node();
  }

  #[inline]
  pub(crate) fn update_in_pre_on_close(&mut self, id: u8) {
    if id == TAG_PRE && self.depth_map[TAG_PRE as usize] == 0 {
      self.in_pre = false;
    }
  }
}
