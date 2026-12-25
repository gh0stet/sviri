import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import 'feedback.dart';
import 'library_model.dart';
import 'rust/api/playlists.dart';
import 'smart_playlist_editor.dart';

/// Asks for a name. Returns null when the user changed their mind.
Future<String?> _askName(
  BuildContext context, {
  required String title,
  required String action,
  String initial = '',
}) => showDialog<String>(
  context: context,
  builder: (_) => _NameDialog(title: title, action: action, initial: initial),
);

class _NameDialog extends StatefulWidget {
  const _NameDialog({required this.title, required this.action, required this.initial});

  final String title;
  final String action;
  final String initial;

  @override
  State<_NameDialog> createState() => _NameDialogState();
}

class _NameDialogState extends State<_NameDialog> {
  late final _name = TextEditingController(text: widget.initial)
    ..selection = TextSelection(baseOffset: 0, extentOffset: widget.initial.length);

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  void _done() {
    final name = _name.text.trim();
    if (name.isNotEmpty) Navigator.pop(context, name);
  }

  @override
  Widget build(BuildContext context) => AlertDialog(
    title: Text(widget.title),
    content: SizedBox(
      width: 360,
      child: TextField(
        controller: _name,
        autofocus: true,
        decoration: const InputDecoration(labelText: 'Name', border: OutlineInputBorder()),
        onSubmitted: (_) => _done(),
      ),
    ),
    actions: [
      TextButton(onPressed: () => Navigator.pop(context), child: const Text('Cancel')),
      ListenableBuilder(
        listenable: _name,
        builder: (_, _) => FilledButton(
          onPressed: _name.text.trim().isEmpty ? null : _done,
          child: Text(widget.action),
        ),
      ),
    ],
  );
}

/// Creates a playlist with [tracks], or an empty one that is then shown.
Future<void> newPlaylist(BuildContext context, LibraryModel model, {Int64List? tracks}) async {
  final name = await _askName(context, title: 'New playlist', action: 'Create');
  if (name == null || !context.mounted) return;
  await attempt(context, 'create the playlist', () async {
    await model.createPlaylist(name, tracks: tracks, open: tracks == null);
    if (tracks != null && context.mounted) {
      notify(context, 'Created $name with ${countSongs(tracks.length)}');
    }
  });
}

Future<void> newSmartPlaylist(BuildContext context, LibraryModel model) async {
  final result = await editSmartPlaylist(context, model);
  if (result == null || !context.mounted) return;
  final (name, rules) = result;
  await attempt(
    context,
    'create the playlist',
    () => model.createPlaylist(name, rules: rules, open: true),
  );
}

Future<void> editRules(BuildContext context, LibraryModel model, Playlist playlist) =>
    attempt(context, 'change the playlist', () async {
      final rules = await model.library.smartRules(playlist: playlist.id);
      if (!context.mounted) return;
      final result = await editSmartPlaylist(context, model, name: playlist.name, rules: rules);
      if (result == null) return;
      final (name, newRules) = result;
      await model.setRules(playlist, newRules);
      if (name != playlist.name) await model.renamePlaylist(playlist, name);
    });

/// Asks which playlist [tracks] go to. It can be a new one.
Future<void> addToPlaylist(BuildContext context, LibraryModel model, Int64List tracks) async {
  final playlists = [...model.playlists.where((playlist) => !playlist.smart)];
  if (playlists.isEmpty) return newPlaylist(context, model, tracks: tracks);
  final choice = await showDialog<(Playlist?,)>(
    context: context,
    builder: (context) => SimpleDialog(
      title: Text('Add ${countSongs(tracks.length)} to'),
      children: [
        SimpleDialogOption(
          onPressed: () => Navigator.pop(context, (null,)),
          child: const _PlaylistChoice(icon: Icons.add, name: 'New playlist'),
        ),
        const Divider(),
        for (final playlist in playlists)
          SimpleDialogOption(
            onPressed: () => Navigator.pop(context, (playlist,)),
            child: _PlaylistChoice(icon: Icons.queue_music, name: playlist.name),
          ),
      ],
    ),
  );
  if (choice == null || !context.mounted) return;
  final (playlist,) = choice;
  if (playlist == null) return newPlaylist(context, model, tracks: tracks);
  await addToChosenPlaylist(context, model, playlist, tracks);
}

Future<void> addToChosenPlaylist(
  BuildContext context,
  LibraryModel model,
  Playlist playlist,
  Int64List tracks,
) => attempt(context, 'add to ${playlist.name}', () async {
  final added = await model.addToPlaylist(playlist.id, tracks);
  if (!context.mounted) return;
  notify(
    context,
    'Added ${countSongs(tracks.length)} to ${playlist.name}',
    undo: () => model.removeItems(added.inner),
  );
});

class _PlaylistChoice extends StatelessWidget {
  const _PlaylistChoice({required this.icon, required this.name});

  final IconData icon;
  final String name;

  @override
  Widget build(BuildContext context) => SizedBox(
    width: 320,
    child: Row(
      spacing: 12,
      children: [
        Icon(icon, size: 20),
        Expanded(child: Text(name, maxLines: 1, overflow: TextOverflow.ellipsis)),
      ],
    ),
  );
}

Future<void> deletePlaylist(BuildContext context, LibraryModel model, Playlist playlist) =>
    attempt(context, 'delete ${playlist.name}', () async {
      await model.deletePlaylist(playlist);
      if (!context.mounted) return;
      notify(
        context,
        'Deleted ${playlist.name}. The songs are still in your library.',
        undo: () => model.restorePlaylist(playlist),
      );
    });

Future<void> renamePlaylist(BuildContext context, LibraryModel model, Playlist playlist) async {
  final name = await _askName(
    context,
    title: 'Rename playlist',
    action: 'Rename',
    initial: playlist.name,
  );
  if (name == null || !context.mounted) return;
  await attempt(context, 'rename it', () => model.renamePlaylist(playlist, name));
}

/// Creates an ordinary playlist with what a smart one holds now.
Future<void> keepCurrentSongs(BuildContext context, LibraryModel model, Playlist playlist) =>
    attempt(context, 'read the songs', () async {
      final ids = await model.library.playlistTracks(playlist: playlist.id);
      if (context.mounted) await newPlaylist(context, model, tracks: ids);
    });

Future<void> removeFromPlaylist(BuildContext context, LibraryModel model, List<int> places) =>
    attempt(context, 'remove from the playlist', () async {
      await model.removeItems(places);
      if (!context.mounted) return;
      notify(
        context,
        'Removed ${countSongs(places.length)} from the playlist',
        undo: () => model.restoreItems(places),
      );
    });
