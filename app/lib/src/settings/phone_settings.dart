import 'package:material_ui/material_ui.dart';

import '../format.dart';
import '../library_model.dart';
import '../phone_link.dart';
import '../phone_player.dart';
import '../settings.dart';
import '../sync_page.dart';
import 'about_group.dart';
import 'appearance_group.dart';
import 'playback_group.dart';
import 'settings_page.dart';
import 'storage_group.dart';
import 'tests_group.dart';

/// What can be set on a phone.
List<Widget> phoneSettings({
  required Settings settings,
  required LibraryModel model,
  required PhonePlayer player,
  required PhoneLink link,
  required Future<void> Function() onScrollTest,
}) => [
  _MusicGroup(model: model, player: player, link: link),
  PlaybackGroup(player: player.here),
  AppearanceGroup(settings: settings),
  StorageGroup(
    dataDir: model.dataDir,
    children: [_DownloadsTile(player: player, link: link)],
  ),
  TestsGroup(model: model, player: player.here, onScrollTest: onScrollTest),
  const AboutGroup(
    privacy:
        'Nothing goes to the internet. If you connect this phone to your computer, the two talk '
        'directly, on your home network. There are no accounts and no statistics.',
  ),
];

/// Where the songs come from.
class _MusicGroup extends StatelessWidget {
  const _MusicGroup({required this.model, required this.player, required this.link});

  final LibraryModel model;
  final PhonePlayer player;
  final PhoneLink link;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([model, link]),
    builder: (context, _) => SettingsGroup(
      title: 'Music',
      children: [
        ListTile(
          leading: const Icon(Icons.library_music_outlined),
          title: const Text('Look for new songs on this phone'),
          subtitle: Text(
            model.status ?? model.message ?? 'Also notices songs that were changed or deleted',
          ),
          onTap: model.busy ? null : model.scanPhone,
        ),
        ListTile(
          leading: const Icon(Icons.computer),
          title: const Text('My computer'),
          subtitle: Text(link.state?.computer ?? 'Not connected'),
          onTap: () => _openSync(context, link, player),
        ),
      ],
    ),
  );
}

class _DownloadsTile extends StatelessWidget {
  const _DownloadsTile({required this.player, required this.link});

  final PhonePlayer player;
  final PhoneLink link;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: link,
    builder: (context, _) => ListTile(
      title: const Text('Songs from my computer'),
      subtitle: Text(formatBytes(link.state?.downloadedBytes ?? 0)),
      onTap: () => _openSync(context, link, player),
    ),
  );
}

void _openSync(BuildContext context, PhoneLink link, PhonePlayer player) => Navigator.push(
  context,
  MaterialPageRoute<void>(
    builder: (_) => SyncPage(link: link, player: player),
  ),
);
