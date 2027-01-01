import 'package:riverpod_annotation/riverpod_annotation.dart';

part 'report_saver.g.dart';

/// Saves [text] as a file where the user picks, with [suggestedName] to
/// start from (spec M5-05, R6). Returns where it went, or null when the
/// user cancelled. Throws when it couldn't be written.
typedef ReportSaver = Future<String?> Function({
  required String suggestedName,
  required String text,
});

/// How this build saves a report as a file, or null when it can't.
///
/// The spec saves through `file_selector` (plan §5.1), which isn't a
/// dependency yet: until it is, there is no saver, and "Save as file" is
/// off. Tests put one in.
@Riverpod(keepAlive: true)
ReportSaver? reportSaver(Ref ref) => null;
