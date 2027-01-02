import 'dart:convert';

import 'package:file_selector/file_selector.dart';
import 'package:riverpod_annotation/riverpod_annotation.dart';

part 'report_saver.g.dart';

/// Saves [text] as a file where the user picks, with [suggestedName] to
/// start from (spec M5-05, R6). [typeLabel] names the file type in the
/// dialog, in the UI's language. Returns where it went, or null when the
/// user cancelled. Throws when it couldn't be written.
typedef ReportSaver = Future<String?> Function({
  required String suggestedName,
  required String typeLabel,
  required String text,
});

/// How this build saves a report as a file: the system's save dialog
/// through `file_selector` (plan §5.1), as plain UTF-8 text. Tests put
/// another one in.
@Riverpod(keepAlive: true)
ReportSaver? reportSaver(Ref ref) => saveWithDialog;

/// Asks where to save [text] in the system's save dialog, then writes it
/// there. Null when the user cancelled.
Future<String?> saveWithDialog({
  required String suggestedName,
  required String typeLabel,
  required String text,
}) async {
  final location = await getSaveLocation(
    suggestedName: suggestedName,
    acceptedTypeGroups: [
      XTypeGroup(label: typeLabel, extensions: const ['txt']),
    ],
  );
  if (location == null) return null;
  final file = XFile.fromData(
    utf8.encode(text),
    mimeType: 'text/plain',
    name: suggestedName,
  );
  await file.saveTo(location.path);
  return location.path;
}
