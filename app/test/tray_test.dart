import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:music_app/src/desktop/tray.dart';
import 'package:music_app/src/library_model.dart';
import 'package:music_app/src/player.dart';
import 'package:music_app/src/rust/api/player.dart' show Levelling;
import 'package:music_app/src/rust/api/tags.dart';
import 'package:music_app/src/settings.dart';
import 'package:music_app/src/settings/settings_page.dart';
import 'package:music_app/src/settings/window_group.dart';

class _Player extends Player {
  final done = <String>[];

  @override
  bool playing = false;
  @override
  String? title;
  @override
  String? artist;

  @override
  int? get trackId => null;
  @override
  String? get cover => null;
  @override
  String? get error => null;
  @override
  Duration get duration => Duration.zero;
  @override
  Duration get position => Duration.zero;
  @override
  int get trackChanges => 0;
  @override
  Levelling get levelling => Levelling.off;
  @override
  void setLevelling(Levelling value) {}
  @override
  Future<void> playFrom(LibraryModel model, int index) async {}
  @override
  Future<void> toggle() async => done.add('toggle');
  @override
  Future<void> editTags(int track, TagChanges changes) async {}
  @override
  Future<void> next() async => done.add('next');
  @override
  Future<void> previous() async => done.add('previous');
  @override
  Future<void> seek(Duration to) async {}

  void play(String artist, String title) {
    this.artist = artist;
    this.title = title;
    playing = true;
    notifyListeners();
  }
}

/// The part in Dart. `windows/runner/` is tested on Windows by `integration_test/tray_test.dart`.
void main() {
  const channel = MethodChannel('music_app/tray');

  testWidgets('both options are off at first, and tell Windows', (tester) async {
    final dir = Directory.systemTemp.createTempSync('music_tray');
    addTearDown(() => dir.deleteSync(recursive: true));
    final calls = <(String, Object?)>[];
    var starts = false;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel, (call) async {
      calls.add((call.method, call.arguments));
      if (call.method == 'setStartWithWindows') starts = call.arguments as bool;
      return call.method == 'startsWithWindows' ? starts : null;
    });
    final player = _Player();
    final tray = Tray(player, Settings.load(dir.path));
    await tester.pumpWidget(
      MaterialApp(
        home: SettingsPage(groups: [WindowGroup(tray: tray)]),
      ),
    );
    await tester.pump();
    List<bool> switches() => [
      for (final tile in tester.widgetList<SwitchListTile>(find.byType(SwitchListTile))) tile.value,
    ];
    expect(switches(), [false, false]);
    expect(calls, contains(('setTray', false)));

    await tester.tap(find.text('Keep running in the tray when closed'));
    await tester.pumpAndSettle();
    expect(calls.last, ('setTray', true));
    await tester.tap(find.text('Start with Windows'));
    await tester.pumpAndSettle();
    expect(calls, contains(('setStartWithWindows', true)));
    expect(switches(), [true, true]);

    // What the icon says and does.
    calls.clear();
    player
      ..play('Björk', 'Jóga')
      ..play('Björk', 'Jóga');
    expect(calls, hasLength(1));
    expect(calls.single.$2, ['Björk - Jóga', true]);
    for (final command in ['toggle', 'next', 'previous']) {
      await tester.binding.defaultBinaryMessenger.handlePlatformMessage(
        channel.name,
        const StandardMethodCodec().encodeMethodCall(MethodCall(command)),
        (_) {},
      );
    }
    expect(player.done, ['toggle', 'next', 'previous']);
    tray.dispose();

    // The next start.
    await tester.pump(const Duration(seconds: 1));
    calls.clear();
    Tray(player, Settings.load(dir.path)).dispose();
    expect(calls.first, ('setTray', true));
  });
}
