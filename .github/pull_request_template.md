## Spec

Closes #<!-- issue number -->

## What changed

-

## Acceptance criteria

<!-- Copy every acceptance criterion from the issue. Tick each one and add its evidence: a test name, CI job, command output or screenshot. -->

- [ ] AC1 …

## How it was tested

<!-- Test-first: show the red run (the test failing before the change), or link the commit that added the failing test. -->

- [ ] Red: tests written first and seen failing (output or commit):
- [ ] Green: locally on macOS
- [ ] CI on Linux and Windows (pull request CI has no macOS job; for a change that could break only on macOS, link a manual full run too)
- [ ] Needs an owner check (what and where):

## Screenshots

<!-- UI change: the app window only, with mock data, light and dark, plus RTL where text or layout changed. No UI: a screenshot of something visible (a CI run, the mock server), or a labelled real-output example in a code block instead of the table. -->

| Light | Dark |
|---|---|
|  |  |

## Deviations from the spec

<!-- "None", or explain each one and link the spec update on the issue. -->

None

## Definition of done

- [ ] Every acceptance criterion is met
- [ ] CI is green (format, lints with warnings as errors, tests, generated code up to date)
- [ ] Tests written first, as the spec's test plan says; every requirement has a test
- [ ] The `Claude review` check is green, and every finding is fixed or answered
- [ ] No secrets in code, logs, URLs or the bridge
- [ ] Docs and the plan updated if behaviour or a decision changed
