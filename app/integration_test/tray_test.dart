import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:integration_test/integration_test.dart';

/// The entry that starts the app with Windows, made by `windows/runner/start_entry.cpp`. The "App"
/// workflow tries the window and the tray from outside, and `test/tray_test.dart` has the part in
/// Dart. Changes the current user's entry for "Music".
void main() {
  IntegrationTestWidgetsFlutterBinding.ensureInitialized();
  const channel = MethodChannel('music_app/tray');
  const windows = r'HKCU\Software\Microsoft\Windows\CurrentVersion';
  const approved = '$windows\\Explorer\\StartupApproved\\Run';

  testWidgets('starting with Windows can be turned on and off', (tester) async {
    Future<bool?> starts() => channel.invokeMethod<bool>('startsWithWindows');
    Future<void> set(String what, bool value) => channel.invokeMethod(what, value);
    String entry() =>
        Process.runSync('reg', ['query', '$windows\\Run', '/v', 'Music']).stdout as String;

    await set('setStartWithWindows', true);
    expect(await starts(), isTrue);
    expect(entry(), contains('"${Platform.resolvedExecutable}"'));
    expect(entry(), isNot(contains('--tray')));
    await set('setTray', true);
    expect(entry(), contains('" --tray'));
    await set('setTray', false);
    expect(entry(), isNot(contains('--tray')));

    // What the Task Manager does when the user turns the entry off there.
    final off = Process.runSync('reg', [
      ...['add', approved, '/v', 'Music', '/t', 'REG_BINARY'],
      ...['/d', '030000000000000000000000', '/f'],
    ]);
    expect(off.exitCode, 0);
    expect(await starts(), isFalse);
    await set('setTray', true);
    expect(await starts(), isFalse, reason: 'only the user may turn it on again');
    await set('setTray', false);
    await set('setStartWithWindows', true);
    expect(await starts(), isTrue);

    await set('setStartWithWindows', false);
    expect(await starts(), isFalse);
    expect(entry(), isNot(contains('Music')));
  }, skip: !Platform.isWindows);
}
