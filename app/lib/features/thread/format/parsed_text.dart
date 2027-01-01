import 'dart:collection';

import 'package:flutter/foundation.dart';

import '../../../core/text/whatsapp_format.dart';

/// The parsed text of a thread's messages (spec M3-11, design notes): each
/// message's text is parsed once, and again only when it changes, so
/// scrolling never parses again.
///
/// It keeps the parse, not the `TextSpan`: a span holds its links' gesture
/// recognizers, which the bubble showing it owns and disposes. Building a
/// span from the nodes is cheap; parsing is the work this saves.
class ParsedTextCache {
  /// A cache of at most [capacity] messages.
  ParsedTextCache({required this.capacity}) : assert(capacity > 0);

  /// The most messages it keeps: past it, it forgets the one used longest
  /// ago.
  final int capacity;

  /// By row id: the text that was parsed, and its nodes. In order of use,
  /// the latest last.
  final LinkedHashMap<int, (String, List<FormatNode>)> _entries =
      LinkedHashMap();

  /// Texts parsed so far, in debug builds.
  @visibleForTesting
  static int debugParses = 0;

  /// [text], the text of message [pk], parsed: from the cache when it
  /// parsed this text of [pk] before.
  List<FormatNode> of(int pk, String text) {
    final kept = _entries.remove(pk);
    if (kept != null && kept.$1 == text) {
      _entries[pk] = kept;
      return kept.$2;
    }
    assert(() {
      debugParses++;
      return true;
    }());
    final nodes = parseWhatsApp(text);
    _entries[pk] = (text, nodes);
    if (_entries.length > capacity) _entries.remove(_entries.keys.first);
    return nodes;
  }
}
