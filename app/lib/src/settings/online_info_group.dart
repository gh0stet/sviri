import 'package:material_ui/material_ui.dart';

import '../desktop/song_info.dart';
import '../desktop/song_info_dialog.dart';
import '../feedback.dart';
import 'settings_page.dart';

/// What may be looked up online.
class OnlineInfoGroup extends StatefulWidget {
  const OnlineInfoGroup({super.key, required this.finder});

  final SongInfoFinder finder;

  @override
  State<OnlineInfoGroup> createState() => _OnlineInfoGroupState();
}

class _OnlineInfoGroupState extends State<OnlineInfoGroup> {
  SongInfoFinder get finder => widget.finder;

  @override
  void initState() {
    super.initState();
    finder.read();
  }

  /// The first time, the dialog says what that means.
  void _setOn(bool on) => on ? SongInfoDialog.show(context, finder) : finder.setOn(false);

  String get _libraryText {
    if (!finder.wholeLibrary) {
      return 'In the background, one song after the other. Nothing is written until you say so';
    }
    if (finder.progress.trouble case final trouble?) return 'Waiting: $trouble';
    return switch (finder.left) {
      null => 'Looking',
      0 => 'All songs were looked up',
      final left => '${countSongs(left)} to go. A large library takes hours',
    };
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: finder,
    builder: (context, _) => SettingsGroup(
      title: 'Missing song info',
      children: [
        SwitchListTile(
          title: const Text('Look it up online'),
          subtitle: const Text('Titles, artists, albums and covers that your songs do not have'),
          value: finder.on,
          onChanged: _setOn,
        ),
        if (finder.on) ...[
          SwitchListTile(
            title: const Text('Lyrics too'),
            subtitle: const Text(lyricsNote),
            value: finder.lyrics,
            onChanged: finder.setLyrics,
          ),
          SwitchListTile(
            title: const Text('Go through the whole library'),
            subtitle: Text(_libraryText),
            value: finder.wholeLibrary,
            onChanged: finder.setWholeLibrary,
          ),
          ListTile(
            title: const Text('Look at what was found'),
            subtitle: Text(
              finder.found.isEmpty
                  ? 'Nothing is waiting'
                  : '${countSongs(finder.found.length)} waiting for you',
            ),
            onTap: () => SongInfoDialog.show(context, finder),
          ),
        ],
      ],
    ),
  );
}
