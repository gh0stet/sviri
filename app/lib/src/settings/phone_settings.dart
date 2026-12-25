import 'package:material_ui/material_ui.dart';

import '../format.dart';
import '../library_model.dart';
import '../phone_link.dart';
import '../phone_player.dart';
import '../settings.dart';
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
  required VoidCallback onSync,
  required VoidCallback onFindMusic,
  required Future<void> Function() onScrollTest,
}) => [
  _MusicGroup(model: model, link: link, onSync: onSync, onFindMusic: onFindMusic),
  PlaybackGroup(player: player.here),
  AppearanceGroup(settings: settings),
  StorageGroup(
    dataDir: model.dataDir,
    children: [_DownloadsTile(link: link, onSync: onSync)],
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
  const _MusicGroup({
    required this.model,
    required this.link,
    required this.onSync,
    required this.onFindMusic,
  });

  final LibraryModel model;
  final PhoneLink link;
  final VoidCallback onSync;
  final VoidCallback onFindMusic;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([model, link]),
    builder: (context, _) => SettingsGroup(
      title: 'Music',
      children: [
        ListTile(
          leading: const Icon(Icons.laptop_rounded),
          title: const Text('My computer'),
          subtitle: Text(link.state?.computer ?? 'Not connected'),
          trailing: const Icon(Icons.chevron_right),
          onTap: onSync,
        ),
        ListTile(
          leading: const Icon(Icons.music_note_outlined),
          title: const Text('Look for new songs on this phone'),
          trailing: model.busy
              ? const SizedBox.square(
                  dimension: 22,
                  child: CircularProgressIndicator(strokeWidth: 2.5),
                )
              : null,
          subtitle: Text(
            model.status ?? model.message ?? 'Also notices songs that were changed or deleted',
          ),
          onTap: model.busy ? null : onFindMusic,
        ),
      ],
    ),
  );
}

class _DownloadsTile extends StatelessWidget {
  const _DownloadsTile({required this.link, required this.onSync});

  final PhoneLink link;
  final VoidCallback onSync;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: link,
    builder: (context, _) => ListTile(
      title: const Text('Songs from my computer'),
      subtitle: Text(formatBytes(link.state?.downloadedBytes ?? 0)),
      onTap: onSync,
    ),
  );
}
