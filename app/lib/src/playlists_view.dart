import 'package:material_ui/material_ui.dart';

import 'feedback.dart';
import 'library_model.dart';
import 'playlist_actions.dart';
import 'rust/api/playlists.dart';

/// All playlists of the phone app.
class PlaylistsView extends StatelessWidget {
  const PlaylistsView({super.key, required this.model, required this.onOpen});

  final LibraryModel model;
  final ValueChanged<Playlist> onOpen;

  @override
  Widget build(BuildContext context) {
    final playlists = model.playlists;
    if (playlists.isEmpty) {
      return Center(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          spacing: 12,
          children: [
            const Text('No playlists yet'),
            FilledButton(
              onPressed: () => newPlaylist(context, model),
              child: const Text('New playlist'),
            ),
            TextButton(
              onPressed: () => newSmartPlaylist(context, model),
              child: const Text('New smart playlist'),
            ),
          ],
        ),
      );
    }
    return ListView.builder(
      itemCount: playlists.length,
      itemBuilder: (_, index) {
        final playlist = playlists[index];
        return ListTile(
          key: ValueKey(playlist.id),
          contentPadding: const EdgeInsets.only(left: 16, right: 4),
          leading: Icon(playlist.smart ? Icons.auto_awesome : Icons.queue_music),
          title: Text(playlist.name, maxLines: 1, overflow: TextOverflow.ellipsis),
          subtitle: playlist.smart ? const Text('Smart playlist') : null,
          trailing: PlaylistMenu(model: model, playlist: playlist),
          onTap: () => onOpen(playlist),
        );
      },
    );
  }
}

class PlaylistMenu extends StatelessWidget {
  const PlaylistMenu({super.key, required this.model, required this.playlist});

  final LibraryModel model;
  final Playlist playlist;

  @override
  Widget build(BuildContext context) => _ActionMenu(
    tooltip: 'Playlist options',
    icon: Icons.more_vert,
    actions: {
      if (playlist.smart) ...{
        'Edit rules': (context) => editRules(context, model, playlist),
        'Save the current songs as a playlist': (context) =>
            keepCurrentSongs(context, model, playlist),
      },
      'Rename': (context) => renamePlaylist(context, model, playlist),
      'Delete': (context) => deletePlaylist(context, model, playlist),
    },
  );
}

class NewPlaylistMenu extends StatelessWidget {
  const NewPlaylistMenu({super.key, required this.model});

  final LibraryModel model;

  @override
  Widget build(BuildContext context) => _ActionMenu(
    tooltip: 'New playlist',
    icon: Icons.add,
    actions: {
      'New playlist': (context) => newPlaylist(context, model),
      'New smart playlist': (context) => newSmartPlaylist(context, model),
    },
  );
}

class _ActionMenu extends StatelessWidget {
  const _ActionMenu({required this.tooltip, required this.icon, required this.actions});

  final String tooltip;
  final IconData icon;

  /// They get a context that outlives the menu, which goes away with a deleted playlist.
  final Map<String, ValueChanged<BuildContext>> actions;

  @override
  Widget build(BuildContext context) => PopupMenuButton<ValueChanged<BuildContext>>(
    tooltip: tooltip,
    icon: Icon(icon),
    onSelected: (action) => action(Navigator.of(context).context),
    itemBuilder: (_) => [
      for (final MapEntry(:key, :value) in actions.entries)
        PopupMenuItem(value: value, child: Text(key)),
    ],
  );
}

/// What is above the songs of a playlist.
class PlaylistHeader extends StatelessWidget {
  const PlaylistHeader({super.key, required this.model, required this.onPlay, required this.onAdd});

  final LibraryModel model;
  final VoidCallback onPlay;

  /// Picks songs for the playlist.
  final VoidCallback onAdd;

  @override
  Widget build(BuildContext context) {
    final playlist = model.playlist;
    if (playlist == null) return const SizedBox.shrink();
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 8),
      child: Row(
        spacing: 8,
        children: [
          Expanded(child: Text(countSongs(model.length))),
          if (playlist.smart)
            TextButton(
              onPressed: () => editRules(context, model, playlist),
              child: const Text('Edit rules'),
            )
          else
            TextButton(onPressed: onAdd, child: const Text('Add songs')),
          FilledButton.icon(
            onPressed: model.length == 0 ? null : onPlay,
            icon: const Icon(Icons.play_arrow),
            label: const Text('Play'),
          ),
        ],
      ),
    );
  }
}
