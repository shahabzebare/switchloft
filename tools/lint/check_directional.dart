// Fails on left/right-only layout code in the app (spec M1-18, R4). Stub.
library;

import 'dart:io';

/// A rule of the check.
final class DirectionalRule {
  /// A rule.
  const DirectionalRule(this.id, this.reason);

  /// Its id, in each finding.
  final String id;

  /// Why it is banned, and what to use.
  final String reason;
}

/// The rules.
const List<DirectionalRule> directionalRules = [];

/// One banned use.
final class Finding {
  /// A finding.
  const Finding(this.path, this.line, this.rule);

  /// The file.
  final String path;

  /// Its line, from 1.
  final int line;

  /// The rule it breaks.
  final DirectionalRule rule;
}

/// The banned uses in [source].
List<Finding> checkSource(String source, {String path = ''}) => const [];

/// The banned uses in the Dart files below [root].
List<Finding> checkTree(String root) => const [];

/// Runs the check; returns the exit code.
int run(List<String> args, {StringSink? out, StringSink? err}) => 0;

void main(List<String> args) {
  exitCode = run(args);
}
