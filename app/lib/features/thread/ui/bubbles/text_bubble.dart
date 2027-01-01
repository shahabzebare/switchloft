import 'dart:async';

import 'package:flutter/gestures.dart';
import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';
import 'package:url_launcher/url_launcher.dart';

import '../../../../core/bridge/core_api.dart';
import '../../../../core/l10n/l10n.dart';
import '../../../../core/text/format_spans.dart';
import '../../../../core/text/text_direction.dart';
import '../../../../core/text/whatsapp_format.dart';
import '../../../../core/theme/emoji_font.dart';
import '../../../../core/theme/theme.dart';
import '../../../../core/theme/tokens.dart';

// The thread's simple text bubble (spec M3-10, design notes): the P0-10
// spike's bubble, on a MessageDto, with colors from the theme's tokens.
// #74 owns the real bubble set: media, tappable quotes and real ticks.

/// Opens a link outside the app.
typedef LinkLauncher = Future<bool> Function(Uri uri);

/// Opens [uri] in the default browser.
Future<bool> launchLinkExternally(Uri uri) =>
    launchUrl(uri, mode: LaunchMode.externalApplication);

/// The text style of message bodies: Inter, with Noto Sans Arabic for
/// Arabic letters, and the flags font on Windows (P0-13 R4).
TextStyle bubbleTextStyle(BuildContext context) => TextStyle(
  fontFamily: SwitchloftFonts.ui,
  fontFamilyFallback: [SwitchloftFonts.arabic, ...emojiFontFallback()],
  fontSize: 14.5,
  height: 1.35,
  color: Theme.of(context).colorScheme.onSurface,
);

/// [text]'s own direction, from its first strong letter; [fallback] when
/// it has none.
TextDirection _directionOf(String text, TextDirection fallback) =>
    switch (firstStrongDirection(text)) {
      StrongDirection.rtl => TextDirection.rtl,
      StrongDirection.ltr => TextDirection.ltr,
      null => fallback,
    };

/// One text message: its sender, the message it answers, its text and its
/// time, at the end for own messages and at the start for others.
///
/// The time is the local `HH:mm`. Own messages show two ticks once the
/// message reached the other device; until #74, nothing before that.
class TextBubble extends StatelessWidget {
  /// The bubble of [message], at most [maxWidth] wide inside.
  const TextBubble({
    super.key,
    required this.message,
    required this.maxWidth,
    this.showSender = true,
    this.launchLink = launchLinkExternally,
  });

  /// The message.
  final MessageDto message;

  /// The widest the bubble's content may be.
  final double maxWidth;

  /// Whether a received message shows who sent it, as in a group.
  final bool showSender;

  /// Opens a tapped link.
  final LinkLauncher launchLink;

  static const double _padding = 8;
  static const double _timeHeight = 14;

  /// The bubbles built so far, in debug builds: a test counts rebuilds with
  /// it (spec M3-10, R8).
  @visibleForTesting
  static int debugBuilds = 0;

  @override
  Widget build(BuildContext context) {
    assert(() {
      debugBuilds++;
      return true;
    }());
    final colors = context.colors;
    final m = message;
    final sender = m.sender;
    final quoted = m.quoted;
    final body = m.body ?? '';
    final content = Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        if (!m.fromMe && showSender && sender != null)
          _SenderLabel(name: sender.displayName),
        if (quoted != null) _QuotePreview(quoted: quoted),
        if (body.isNotEmpty)
          TextBody(
            key: ValueKey('body-${m.pk}'),
            text: body,
            launchLink: launchLink,
          ),
      ],
    );
    return Padding(
      padding: const EdgeInsetsDirectional.symmetric(
        horizontal: 12,
        vertical: 2,
      ),
      child: Align(
        alignment: m.fromMe
            ? AlignmentDirectional.centerEnd
            : AlignmentDirectional.centerStart,
        child: ConstrainedBox(
          constraints: BoxConstraints(
            minWidth: 64,
            maxWidth: maxWidth + 2 * _padding,
          ),
          child: Semantics(
            container: true,
            child: DecoratedBox(
              decoration: BoxDecoration(
                color: m.fromMe ? colors.bubbleOut : colors.bubbleIn,
                borderRadius: BorderRadius.circular(8),
              ),
              child: Padding(
                padding: const EdgeInsetsDirectional.fromSTEB(
                  _padding,
                  6,
                  _padding,
                  4,
                ),
                // The time sits in its own row at the bottom end. A Stack
                // keeps the bubble as wide as its content, without
                // intrinsic layout.
                child: Stack(
                  children: [
                    Padding(
                      padding: const EdgeInsetsDirectional.only(
                        bottom: _timeHeight,
                      ),
                      child: content,
                    ),
                    PositionedDirectional(
                      end: 0,
                      bottom: 0,
                      child: _TimeLabel(message: m),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Who sent a received message, in the direction of its first strong
/// letter: a number reads left to right, even in an RTL app.
class _SenderLabel extends StatelessWidget {
  const _SenderLabel({required this.name});

  final String name;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsetsDirectional.only(bottom: 2),
    child: Text(
      name,
      textDirection: _directionOf(name, TextDirection.ltr),
      style: TextStyle(
        fontFamily: SwitchloftFonts.ui,
        fontSize: 12.5,
        fontWeight: FontWeight.w600,
        color: context.colors.accent,
      ),
    ),
  );
}

/// The time, and the ticks of an own message that reached the other
/// device, at the bubble's end.
class _TimeLabel extends StatelessWidget {
  const _TimeLabel({required this.message});

  final MessageDto message;

  static bool _delivered(AckDto? ack) => switch (ack) {
    AckDto.device || AckDto.read || AckDto.played => true,
    AckDto.error || AckDto.pending || AckDto.server || null => false,
  };

  @override
  Widget build(BuildContext context) {
    final time = DateTime.fromMillisecondsSinceEpoch(message.ts * 1000);
    String two(int n) => n.toString().padLeft(2, '0');
    final color = Theme.of(context).colorScheme.onSurfaceVariant;
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          '${two(time.hour)}:${two(time.minute)}',
          key: ValueKey('time-${message.pk}'),
          style: TextStyle(
            fontFamily: SwitchloftFonts.ui,
            fontSize: 11,
            height: 1.2,
            color: color,
          ),
        ),
        if (message.fromMe && _delivered(message.ack)) ...[
          const SizedBox(width: 3),
          Icon(
            Icons.done_all,
            key: ValueKey('ticks-${message.pk}'),
            size: 14,
            color: color,
          ),
        ],
      ],
    );
  }
}

/// The message a message answers, above its text: who sent it and one
/// line of it. Not a button yet: #74 makes it one.
class _QuotePreview extends StatelessWidget {
  const _QuotePreview({required this.quoted});

  final QuotedDto quoted;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final accent = context.colors.accent;
    final body = quoted.body ?? '';
    final text = body.isNotEmpty
        ? body
        : (quoted.kind == MessageKindDto.text ? '' : context.l10n.threadMedia);
    final sender = quoted.senderName;
    return Container(
      margin: const EdgeInsetsDirectional.only(bottom: 4),
      padding: const EdgeInsetsDirectional.fromSTEB(8, 4, 8, 4),
      decoration: BoxDecoration(
        color: theme.colorScheme.onSurface.withValues(alpha: 0.06),
        border: BorderDirectional(start: BorderSide(color: accent, width: 3)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          if (sender != null)
            Text(
              sender,
              textDirection: _directionOf(sender, TextDirection.ltr),
              style: TextStyle(
                fontFamily: SwitchloftFonts.ui,
                fontSize: 12.5,
                fontWeight: FontWeight.w600,
                color: accent,
              ),
            ),
          Text(
            text,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            textDirection: _directionOf(text, Directionality.of(context)),
            style: bubbleTextStyle(
              context,
            ).copyWith(fontSize: 13, color: theme.colorScheme.onSurfaceVariant),
          ),
        ],
      ),
    );
  }
}

/// A tap recognizer for links that counts live instances in debug builds,
/// so tests can check that bubbles dispose them.
class LinkTapRecognizer extends TapGestureRecognizer {
  /// A recognizer.
  LinkTapRecognizer() {
    assert(() {
      debugLiveCount++;
      return true;
    }());
  }

  /// Recognizers created and not yet disposed (debug builds only).
  @visibleForTesting
  static int debugLiveCount = 0;

  @override
  void dispose() {
    assert(() {
      debugLiveCount--;
      return true;
    }());
    super.dispose();
  }
}

/// The formatted text of a bubble, in the direction of its first strong
/// letter, or the app's without one. Owns the recognizers for its links and
/// disposes them.
class TextBody extends StatefulWidget {
  /// [text], formatted, with its links opened by [launchLink].
  const TextBody({super.key, required this.text, required this.launchLink});

  /// The message text, with WhatsApp's markers.
  final String text;

  /// Opens a tapped link.
  final LinkLauncher launchLink;

  @override
  State<TextBody> createState() => _TextBodyState();
}

class _TextBodyState extends State<TextBody> {
  final List<LinkTapRecognizer> _recognizers = [];
  TextSpan? _span;
  FormatStyles? _styles;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _styles = _formatStyles(context);
    _span = null;
  }

  @override
  void didUpdateWidget(TextBody oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (oldWidget.text != widget.text ||
        oldWidget.launchLink != widget.launchLink) {
      _span = null;
    }
  }

  TextSpan _buildSpan() {
    // The current RichText still holds the old recognizers until this frame
    // is laid out, so dispose them after the frame.
    final old = List.of(_recognizers);
    _recognizers.clear();
    if (old.isNotEmpty) {
      SchedulerBinding.instance.addPostFrameCallback((_) {
        for (final recognizer in old) {
          recognizer.dispose();
        }
      });
    }
    return buildFormattedSpan(
      parseWhatsApp(widget.text),
      _styles!,
      linkRecognizer: (url) {
        final recognizer = LinkTapRecognizer()..onTap = () => _open(url);
        _recognizers.add(recognizer);
        return recognizer;
      },
    );
  }

  void _open(String url) {
    final uri = Uri.tryParse(url);
    if (uri == null || (uri.scheme != 'https' && uri.scheme != 'http')) return;
    unawaited(widget.launchLink(uri));
  }

  @override
  void dispose() {
    for (final recognizer in _recognizers) {
      recognizer.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    return Text.rich(
      _span ??= _buildSpan(),
      textDirection: _directionOf(widget.text, Directionality.of(context)),
      style: bubbleTextStyle(context),
    );
  }

  static FormatStyles _formatStyles(BuildContext context) {
    final theme = Theme.of(context);
    final colors = theme.colorScheme;
    return FormatStyles(
      bold: const TextStyle(fontWeight: FontWeight.w700),
      italic: const TextStyle(fontStyle: FontStyle.italic),
      strike: const TextStyle(decoration: TextDecoration.lineThrough),
      code: TextStyle(
        fontFamily: SwitchloftFonts.mono,
        fontSize: 13,
        backgroundColor: colors.onSurface.withValues(alpha: 0.08),
      ),
      codeBlock: const TextStyle(
        fontFamily: SwitchloftFonts.mono,
        fontSize: 13,
      ),
      quote: TextStyle(color: colors.onSurfaceVariant),
      link: TextStyle(
        color: SwitchloftBubbleColors.link(theme.brightness),
        decoration: TextDecoration.underline,
      ),
      mention: TextStyle(
        color: context.colors.accent,
        fontWeight: FontWeight.w600,
      ),
    );
  }
}
