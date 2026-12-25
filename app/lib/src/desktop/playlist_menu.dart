import 'dart:io';

import 'package:file_selector/file_selector.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import '../feedback.dart';
import '../library_model.dart';
import '../playlist_actions.dart';
import '../rust/api/playlists.dart';
import 'desktop_player.dart';

const _playlistFiles = XTypeGroup(
  label: 'Playlists',
  extensions: ['m3u8', 'm3u'],
  uniformTypeIdentifiers: ['public.m3u-playlist'],
);

Future<void> importPlaylist(BuildContext context, LibraryModel model) async {
  final file = await openFile(acceptedTypeGroups: [_playlistFiles], confirmButtonText: 'Import');
  if (file == null || !context.mounted) return;
  await attempt(context, 'import ${file.name}', () async {
    final import = await model.library.importPlaylist(file: file.path);
    await model.loadPlaylists();
    if (import.playlist case final id?) model.openPlaylist(id);
    if (!context.mounted) return;
    if (import.notFound.isEmpty) {
      notify(context, 'Imported ${countSongs(import.added)}');
      return;
    }
    await showDialog<void>(
      context: context,
      builder: (_) => _ImportReport(import: import),
    );
  });
}

/// Which songs of an imported playlist are missing.
class _ImportReport extends StatelessWidget {
  const _ImportReport({required this.import});

  final PlaylistImport import;

  @override
  Widget build(BuildContext context) {
    final missing = import.notFound;
    final total = import.added + missing.length;
    return AlertDialog(
      title: Text(
        import.playlist == null
            ? 'None of the songs are in your library'
            : 'Found ${import.added} of ${countSongs(total)}',
      ),
      content: SizedBox(
        width: 560,
        height: 320,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          spacing: 12,
          children: [
            Text(
              import.playlist == null
                  ? 'No playlist was created. The file names these songs:'
                  : 'These could not be matched to a song in your library:',
            ),
            Expanded(
              child: SelectionArea(
                child: ListView.builder(
                  itemCount: missing.length,
                  itemBuilder: (_, index) => Padding(
                    padding: const EdgeInsets.symmetric(vertical: 2),
                    child: Text(missing[index], style: Theme.of(context).textTheme.bodySmall),
                  ),
                ),
              ),
            ),
          ],
        ),
      ),
      actions: [FilledButton(onPressed: () => Navigator.pop(context), child: const Text('Close'))],
    );
  }
}

/// A file name that every system accepts.
String playlistFileName(String playlist) {
  final name = playlist
      .replaceAll(RegExp(r'[<>:"/\\|?*\x00-\x1f]'), '_')
      .replaceAll(RegExp(r'^[. ]+|[. ]+$'), '');
  return '${name.isEmpty ? 'Playlist' : name}.m3u8';
}

/// Where to write a playlist when the user chose [path]. Anything that is not named like a
/// playlist gets the extension, so that picking a song by accident does not overwrite it.
String playlistPath(String path) =>
    RegExp(r'\.m3u8?$', caseSensitive: false).hasMatch(path) ? path : '$path.m3u8';

Future<void> exportPlaylist(BuildContext context, LibraryModel model, Playlist playlist) async {
  final location = await getSaveLocation(
    acceptedTypeGroups: [_playlistFiles],
    suggestedName: playlistFileName(playlist.name),
  );
  if (location == null || !context.mounted) return;
  final path = playlistPath(location.path);
  await attempt(context, 'export ${playlist.name}', () async {
    // The dialog has asked about replacing the file it knew, which is another one.
    if (path != location.path && File(path).existsSync()) {
      throw FileSystemException('$path already exists');
    }
    await model.library.exportPlaylist(playlist: playlist.id, file: path);
    if (context.mounted) notify(context, 'Saved $path');
  });
}

/// Everything that can be done with a playlist.
List<PopupMenuEntry<VoidCallback>> playlistMenu(
  BuildContext context,
  LibraryModel model,
  DesktopPlayer player,
  Playlist playlist,
) {
  Future<Int64List> tracks() => model.library.playlistTracks(playlist: playlist.id);
  return [
    menuItem(
      'Play',
      () => attempt(
        context,
        'play it',
        () async => player.playIds(await tracks(), from: playlist.name),
      ),
    ),
    menuItem(
      'Add to queue',
      () => attempt(context, 'add it to the queue', () async => player.enqueue(await tracks())),
    ),
    const PopupMenuDivider(),
    if (playlist.smart) ...[
      menuItem('Edit rules', () => editRules(context, model, playlist)),
      menuItem(
        'Save the current songs as a playlist',
        () => keepCurrentSongs(context, model, playlist),
      ),
    ],
    menuItem('Rename', () => renamePlaylist(context, model, playlist)),
    menuItem('Export as M3U', () => exportPlaylist(context, model, playlist)),
    menuItem('Delete', () => deletePlaylist(context, model, playlist)),
  ];
}
