import 'dart:async';

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

// Spike code (P0-12, #13): how text is selected and copied in the thread.
// The mode is chosen in this one place, so #74 can keep the chosen mode.

/// How the thread's text can be selected (P0-12 R1).
enum SelectionMode {
  /// Mode A: one `SelectionArea` around the whole scroll view, so a drag
  /// can select across bubbles.
  area('Selection across bubbles'),

  /// Mode B: each bubble is selectable on its own, with a Copy action for
  /// the whole message.
  perBubble('Selection per bubble');

  const SelectionMode(this.label);

  /// What the debug toggle says.
  final String label;
}

/// Applies a [SelectionMode] to the thread: one `SelectionArea` around the
/// whole scroll view in mode A, and one around each bubble in mode B (see
/// [bubble]). Bubbles leave their metadata out of selection themselves.
class ThreadSelection extends StatelessWidget {
  const ThreadSelection({super.key, required this.mode, required this.child});

  final SelectionMode mode;

  /// The thread's scroll view.
  final Widget child;

  /// Wraps one bubble's [child] for the mode of the nearest
  /// [ThreadSelection]. [body] is the message text that Copy copies in
  /// mode B.
  static Widget bubble(
    BuildContext context, {
    required String body,
    required Widget child,
  }) => switch (context
      .dependOnInheritedWidgetOfExactType<_SelectionModeScope>()
      ?.mode) {
    SelectionMode.area => _LineEnd(child: child),
    SelectionMode.perBubble => _BubbleSelection(body: body, child: child),
    null => child,
  };

  @override
  Widget build(BuildContext context) => _SelectionModeScope(
    mode: mode,
    child: switch (mode) {
      SelectionMode.area => _AreaSelection(child: child),
      SelectionMode.perBubble => child,
    },
  );
}

class _SelectionModeScope extends InheritedWidget {
  const _SelectionModeScope({required this.mode, required super.child});

  final SelectionMode mode;

  @override
  bool updateShouldNotify(_SelectionModeScope oldWidget) =>
      mode != oldWidget.mode;
}

/// Without this, a selection across bubbles copies their texts run
/// together: Flutter joins the selected content of a `SelectionArea`'s
/// children with nothing between them. Each bubble's content ends with a
/// line break here, and the copy drops the last one.
String _withoutLastLineEnd(String text) =>
    text.endsWith('\n') ? text.substring(0, text.length - 1) : text;

/// Directional isolates (U+2066 to U+2069) that the bubbles add around
/// mentions (P0-13). They only steer layout, so a copy leaves them out.
final RegExp _isolates = RegExp('[\u2066-\u2069]');

/// The selected text as it is copied: no isolates, no last line break.
String _copyText(String selected) =>
    _withoutLastLineEnd(selected.replaceAll(_isolates, ''));

/// Mode A: one selection across the whole thread. Copy (Cmd/Ctrl+C or the
/// context menu) copies the selected texts, one line per bubble.
class _AreaSelection extends StatefulWidget {
  const _AreaSelection({required this.child});

  final Widget child;

  @override
  State<_AreaSelection> createState() => _AreaSelectionState();
}

class _AreaSelectionState extends State<_AreaSelection> {
  SelectedContent? _selected;

  Future<void> _copy() async {
    final text = _selected?.plainText ?? '';
    if (text.isEmpty) return;
    await Clipboard.setData(ClipboardData(text: _copyText(text)));
  }

  @override
  Widget build(BuildContext context) => Actions(
    // SelectableRegion's own copy action is overridable: this one wins.
    actions: {
      CopySelectionTextIntent: CallbackAction<CopySelectionTextIntent>(
        onInvoke: (_) {
          unawaited(_copy());
          return null;
        },
      ),
    },
    child: SelectionArea(
      onSelectionChanged: (content) => _selected = content,
      contextMenuBuilder: (context, state) =>
          AdaptiveTextSelectionToolbar.buttonItems(
            anchors: state.contextMenuAnchors,
            buttonItems: [
              for (final item in state.contextMenuButtonItems)
                if (item.type == ContextMenuButtonType.copy)
                  item.copyWith(
                    onPressed: () {
                      unawaited(_copy());
                      state.hideToolbar();
                    },
                  )
                else
                  item,
            ],
          ),
      child: widget.child,
    ),
  );
}

/// Mode A, per bubble: the bubble's selected text ends with a line break,
/// so texts copied across bubbles are one line each.
class _LineEnd extends StatefulWidget {
  const _LineEnd({required this.child});

  final Widget child;

  @override
  State<_LineEnd> createState() => _LineEndState();
}

class _LineEndState extends State<_LineEnd> {
  final _delegate = _LineEndDelegate();

  @override
  void dispose() {
    _delegate.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) =>
      SelectionContainer(delegate: _delegate, child: widget.child);
}

class _LineEndDelegate extends StaticSelectionContainerDelegate {
  @override
  SelectedContent? getSelectedContent() {
    final content = super.getSelectedContent();
    return content == null
        ? null
        : SelectedContent(plainText: '${content.plainText}\n');
  }
}

/// Mode B: one bubble, selectable on its own (R5). Cmd/Ctrl+C copies the
/// selection, or the whole message when nothing is selected; the context
/// menu's Copy always copies the whole message. A click focuses the bubble.
class _BubbleSelection extends StatefulWidget {
  const _BubbleSelection({required this.body, required this.child});

  final String body;
  final Widget child;

  @override
  State<_BubbleSelection> createState() => _BubbleSelectionState();
}

class _BubbleSelectionState extends State<_BubbleSelection> {
  final _focus = FocusNode(debugLabel: 'bubble selection');
  SelectedContent? _selected;

  @override
  void dispose() {
    _focus.dispose();
    super.dispose();
  }

  Future<void> _copy({required bool whole}) async {
    final selected = _copyText(_selected?.plainText ?? '');
    final text = whole || selected.isEmpty ? widget.body : selected;
    await Clipboard.setData(ClipboardData(text: text));
  }

  @override
  Widget build(BuildContext context) => Actions(
    actions: {
      CopySelectionTextIntent: CallbackAction<CopySelectionTextIntent>(
        onInvoke: (_) {
          unawaited(_copy(whole: false));
          return null;
        },
      ),
    },
    child: Listener(
      onPointerDown: (_) => _focus.requestFocus(),
      child: SelectionArea(
        focusNode: _focus,
        onSelectionChanged: (content) => _selected = content,
        contextMenuBuilder: (context, state) =>
            AdaptiveTextSelectionToolbar.buttonItems(
              anchors: state.contextMenuAnchors,
              buttonItems: [
                ContextMenuButtonItem(
                  type: ContextMenuButtonType.copy,
                  onPressed: () {
                    unawaited(_copy(whole: true));
                    state.hideToolbar();
                  },
                ),
              ],
            ),
        child: widget.child,
      ),
    ),
  );
}
