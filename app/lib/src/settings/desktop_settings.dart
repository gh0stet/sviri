import 'dart:io';

import 'package:material_ui/material_ui.dart';

import '../desktop/desktop_player.dart';
import '../desktop/desktop_sync.dart';
import '../desktop/song_info.dart';
import '../desktop/tray.dart';
import '../desktop/updater.dart';
import '../library_model.dart';
import '../settings.dart';
import 'about_group.dart';
import 'appearance_group.dart';
import 'folders_group.dart';
import 'online_info_group.dart';
import 'playback_group.dart';
import 'settings_page.dart';
import 'sharing_group.dart';
import 'storage_group.dart';
import 'updates_group.dart';
import 'window_group.dart';

/// What can be set on a computer, in two columns of groups.
(List<Widget>, List<Widget>) desktopSettings({
  required Settings settings,
  required LibraryModel model,
  required DesktopPlayer player,
  required DesktopSync sync,
  required SongInfoFinder info,
  Updater? updater,
  Tray? tray,
}) => (
  [
    FoldersGroup(model: model),
    PlaybackGroup(
      player: player,
      more: [
        AutoplayTiles(player: player),
        if (player.needsScreen) KeepScreenOnTile(player: player),
      ],
    ),
    OnlineInfoGroup(finder: info),
    StorageGroup(dataDir: model.dataDir, onOpenFolder: () => _openFolder(model.dataDir)),
  ],
  [
    AppearanceGroup(settings: settings),
    if (tray != null) WindowGroup(tray: tray),
    SharingGroup(sync: sync),
    if (updater != null) UpdatesGroup(updater: updater),
    const AboutGroup(
      privacy:
          'Nothing, unless you turn it on. Phones that you have added talk to this computer '
          'directly, on your home network. Checking for updates asks GitHub for the newest '
          'version. Looking up missing song info sends the names of songs to MusicBrainz and the '
          'Cover Art Archive, and for lyrics to LRCLIB. There are no accounts and no statistics.',
    ),
  ],
);

class AutoplayTiles extends StatelessWidget {
  const AutoplayTiles({super.key, required this.player});

  final DesktopPlayer player;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (context, _) => Column(
      children: [
        SwitchListTile(
          title: const Text('Autoplay'),
          subtitle: const Text('When your queue ends, go on with similar songs from your library'),
          value: player.autoplay,
          onChanged: player.setAutoplay,
        ),
        if (player.autoplay)
          ChoiceTile(
            title: 'After a single song from Songs or a search',
            value: player.afterSong,
            choices: const {
              AfterSong.mix: 'Play a mix of similar songs',
              AfterSong.list: 'Play the rest of the list',
            },
            onChanged: player.setAfterSong,
          ),
      ],
    ),
  );
}

class KeepScreenOnTile extends StatelessWidget {
  const KeepScreenOnTile({super.key, required this.player});

  final DesktopPlayer player;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (context, _) => SwitchListTile(
      title: const Text('Keep the screen on while playing on battery'),
      subtitle: const Text(
        'Without this, Windows puts this laptop to sleep a few minutes after its usual time, even '
        'while music plays. It uses more battery. To let the screen turn off instead, set sleep '
        'on battery to "Never" in the Windows settings.',
      ),
      value: player.keepScreenOn,
      onChanged: player.setKeepScreenOn,
    ),
  );
}

Future<void> _openFolder(String path) => Process.start(
  switch (Platform.operatingSystem) {
    'windows' => 'explorer.exe',
    'macos' => 'open',
    _ => 'xdg-open',
  },
  [path],
);
