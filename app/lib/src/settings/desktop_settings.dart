import 'dart:io';

import 'package:material_ui/material_ui.dart';

import '../desktop/desktop_player.dart';
import '../desktop/desktop_sync.dart';
import '../desktop/tray.dart';
import '../desktop/updater.dart';
import '../library_model.dart';
import '../settings.dart';
import 'about_group.dart';
import 'appearance_group.dart';
import 'folders_group.dart';
import 'playback_group.dart';
import 'sharing_group.dart';
import 'storage_group.dart';
import 'updates_group.dart';
import 'window_group.dart';

/// What can be set on a computer.
List<Widget> desktopSettings({
  required Settings settings,
  required LibraryModel model,
  required DesktopPlayer player,
  required DesktopSync sync,
  Updater? updater,
  Tray? tray,
}) => [
  FoldersGroup(model: model),
  PlaybackGroup(player: player),
  if (tray != null) WindowGroup(tray: tray),
  SharingGroup(sync: sync),
  AppearanceGroup(settings: settings),
  if (updater != null) UpdatesGroup(updater: updater),
  StorageGroup(dataDir: model.dataDir, onOpenFolder: () => _openFolder(model.dataDir)),
  const AboutGroup(
    privacy:
        'Nothing, unless you turn it on. Phones that you have added talk to this computer '
        'directly, on your home network. Checking for updates asks GitHub for the newest version. '
        'There are no accounts and no statistics.',
  ),
];

Future<void> _openFolder(String path) => Process.start(
  switch (Platform.operatingSystem) {
    'windows' => 'explorer.exe',
    'macos' => 'open',
    _ => 'xdg-open',
  },
  [path],
);
