import 'dart:async';

import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

// Selecting and copying a bubble's text (spec M3-11, R11), as P0-12 (#13)
// decided: each bubble is selectable on its own (its mode B), because a
// selection across bubbles leaves out runs of mixed Arabic and English
// text when it copies them (docs/spikes/P0-12-selection.md).

/// Directional isolates (U+2066 to U+2069) that bubbles put around mentions
/// and names. They only steer layout, so a copy leaves them out.
final RegExp _isolates = RegExp('[\u2066-\u2069]');

/// One bubble's text, selectable on its own: Cmd/Ctrl+C copies the
/// selection, or the whole message when nothing is selected, and the
/// context menu's Copy copies the whole message. A click focuses the
/// bubble. The whole message is copied as sent, with WhatsApp's markers,
/// so it pastes back into a chat with its formatting.
class BubbleSelection extends StatefulWidget {
  /// [child], selectable, with [text] as the whole message.
  const BubbleSelection({super.key, required this.text, required this.child});

  /// The message's text as sent.
  final String text;

  /// The bubble's text. Keep the sender, quote and time out of it.
  final Widget child;

  @override
  State<BubbleSelection> createState() => _BubbleSelectionState();
}

class _BubbleSelectionState extends State<BubbleSelection> {
  final _focus = FocusNode(debugLabel: 'bubble selection');
  SelectedContent? _selected;

  @override
  void dispose() {
    _focus.dispose();
    super.dispose();
  }

  Future<void> _copy({required bool whole}) async {
    final selected = (_selected?.plainText ?? '').replaceAll(_isolates, '');
    final text = whole || selected.isEmpty ? widget.text : selected;
    await Clipboard.setData(ClipboardData(text: text));
  }

  @override
  Widget build(BuildContext context) => Actions(
    // SelectableRegion's own copy action is overridable: this one wins.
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
