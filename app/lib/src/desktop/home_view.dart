import 'dart:async';
import 'dart:math';

import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../library_model.dart';
import '../rust/api/discover.dart';
import '../rust/api/library.dart';
import '../theme.dart';
import 'desktop_player.dart';
import 'track_table.dart';
import 'waveform.dart';

/// What was played and added lately.
class HomeView extends StatefulWidget {
  const HomeView({
    super.key,
    required this.model,
    required this.player,
    required this.onOpenAlbum,
    required this.onOpenFolder,
    required this.onShowAdded,
    required this.onMenu,
    required this.onRate,
  });

  final LibraryModel model;
  final DesktopPlayer player;
  final ValueChanged<Album> onOpenAlbum;

  /// Gets a [SongFolder.path].
  final ValueChanged<String> onOpenFolder;
  final VoidCallback onShowAdded;

  /// A right click on songs that go by the name `from`.
  final void Function(Int64List ids, Offset position, VoidCallback onPlay) onMenu;
  final void Function(Int64List ids, int stars) onRate;

  @override
  State<HomeView> createState() => _HomeViewState();
}

class _HomeViewState extends State<HomeView> {
  static const _mostCards = 12;
  static const _songs = 10;

  List<Recent> _played = const [];
  List<TrackRow> _added = const [];
  int? _selected;
  bool _loading = false;
  bool _again = false;

  LibraryModel get model => widget.model;
  DesktopPlayer get player => widget.player;

  @override
  void initState() {
    super.initState();
    // Also when a play was counted, because the page then reads its rows again.
    model.addListener(_load);
    unawaited(_load());
  }

  @override
  void dispose() {
    model.removeListener(_load);
    super.dispose();
  }

  /// One at a time. A scan changes the library more often than it can be read.
  Future<void> _load() async {
    _again = true;
    if (_loading) return;
    _loading = true;
    try {
      while (_again && mounted) {
        _again = false;
        final played = await model.library.recentlyPlayed(limit: _mostCards);
        final ids = await model.library.trackIds(order: TrackOrder.recentlyAdded);
        final added = model.library.rows(
          ids: Int64List.sublistView(ids.inner, 0, min(_songs, ids.length)),
        );
        if (!mounted) return;
        setState(() {
          _played = played;
          _added = added;
        });
      }
    } finally {
      _loading = false;
    }
  }

  @override
  Widget build(BuildContext context) => ListView(
    padding: const EdgeInsets.only(bottom: 24),
    children: [
      _NowPlaying(player: player),
      if (_played.isNotEmpty) ...[const _Title('Recently played'), _cards()],
      if (_added.isNotEmpty) ...[
        _Title('Recently added', onViewAll: widget.onShowAdded),
        ListenableBuilder(
          listenable: player,
          builder: (context, _) => Column(
            children: [
              for (final song in _added) SizedBox(height: trackRowHeight, child: _row(song)),
            ],
          ),
        ),
      ],
    ],
  );

  Widget _row(TrackRow song) {
    final ids = Int64List.fromList([song.id]);
    void play() => player.playSong(
      song,
      list: Int64List.fromList([for (final song in _added) song.id]),
      from: 'Recently added',
    );
    return TrackTableRow(
      key: ValueKey(song.id),
      track: song,
      selected: _selected == song.id,
      current: player.track?.id == song.id,
      onSelect: () => setState(() => _selected = song.id),
      onPlay: play,
      onMenu: (position) {
        setState(() => _selected = song.id);
        widget.onMenu(ids, position, play);
      },
      onRate: (stars) => widget.onRate(ids, stars),
      dragIndex: null,
    );
  }

  /// One row, as many as fit.
  Widget _cards() => Padding(
    padding: const EdgeInsets.symmetric(horizontal: 20),
    child: LayoutBuilder(
      builder: (context, constraints) {
        final count = max(2, (constraints.maxWidth / 184).ceil());
        return Row(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            for (var i = 0; i < count; i++)
              Expanded(child: i < _played.length ? _card(_played[i]) : const SizedBox.shrink()),
          ],
        );
      },
    ),
  );

  Widget _card(Recent recent) {
    if (recent.album case final album?) {
      return RecentCard(
        title: album.title,
        subtitle: album.artist ?? 'Various artists',
        picture: (size) => Cover(path: album.cover, size: size, radius: 10),
        onOpen: () => widget.onOpenAlbum(album),
        onMenu: (position) => widget.onMenu(
          album.trackIds,
          position,
          () => player.playIds(album.trackIds, from: album.title),
        ),
      );
    }
    final folder = recent.folder!;
    return RecentCard(
      title: folder.name,
      subtitle: 'Folder',
      picture: (size) => FolderPicture(size: size),
      onOpen: () => widget.onOpenFolder(folder.path),
      onMenu: (position) async {
        final ids = await model.library.allSongsInFolder(onComputer: false, path: folder.path);
        if (mounted) {
          widget.onMenu(ids, position, () => player.playIds(ids, from: folder.name));
        }
      },
    );
  }
}

/// The current song and its waveform.
class _NowPlaying extends StatelessWidget {
  const _NowPlaying({required this.player});

  final DesktopPlayer player;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (context, _) {
      if (!player.hasTrack) return const SizedBox.shrink();
      final theme = Theme.of(context);
      return Container(
        margin: const EdgeInsets.fromLTRB(28, 4, 28, 8),
        padding: const EdgeInsets.symmetric(horizontal: 22, vertical: 14),
        decoration: BoxDecoration(
          color: SviriColors.of(context).panel,
          borderRadius: BorderRadius.circular(14),
        ),
        child: Row(
          children: [
            Cover(path: player.cover, size: 60),
            const SizedBox(width: 14),
            Expanded(
              flex: 2,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    player.playing ? 'Now playing' : 'Paused',
                    style: theme.textTheme.bodySmall!.copyWith(
                      color: theme.colorScheme.primary,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                  Text(
                    player.title!,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.titleMedium!.copyWith(fontWeight: FontWeight.w700),
                  ),
                  Text(
                    player.artistOrFolder,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.bodySmall!.copyWith(
                      color: theme.colorScheme.onSurfaceVariant,
                    ),
                  ),
                ],
              ),
            ),
            const SizedBox(width: 20),
            Expanded(flex: 6, child: WaveformBar(player: player)),
          ],
        ),
      );
    },
  );
}

class _Title extends StatelessWidget {
  const _Title(this.text, {this.onViewAll});

  final String text;
  final VoidCallback? onViewAll;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(28, 14, 20, 6),
    child: Row(
      children: [
        Expanded(
          child: Semantics(
            header: true,
            child: Text(
              text,
              style: Theme.of(context).textTheme.titleLarge!.copyWith(fontWeight: FontWeight.w700),
            ),
          ),
        ),
        if (onViewAll != null) TextButton(onPressed: onViewAll, child: const Text('View all')),
      ],
    ),
  );
}

/// A picture with a name, like those of albums and artists.
class RecentCard extends StatelessWidget {
  const RecentCard({
    super.key,
    required this.title,
    required this.subtitle,
    required this.picture,
    required this.onOpen,
    required this.onMenu,
  });

  final String title;
  final String subtitle;
  final Widget Function(double size) picture;
  final VoidCallback onOpen;
  final ValueChanged<Offset> onMenu;

  @override
  Widget build(BuildContext context) {
    final text = Theme.of(context).textTheme;
    return InkWell(
      borderRadius: BorderRadius.circular(10),
      onTap: onOpen,
      onSecondaryTapUp: (details) => onMenu(details.globalPosition),
      child: Padding(
        padding: const EdgeInsets.all(8),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            LayoutBuilder(builder: (_, constraints) => picture(constraints.maxWidth)),
            const SizedBox(height: 6),
            Text(title, maxLines: 1, overflow: TextOverflow.ellipsis, style: text.titleSmall),
            Text(
              subtitle,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: text.bodySmall!.copyWith(
                color: Theme.of(context).colorScheme.onSurfaceVariant,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class FolderPicture extends StatelessWidget {
  const FolderPicture({super.key, required this.size});

  final double size;

  @override
  Widget build(BuildContext context) => Container(
    width: size,
    height: size,
    decoration: BoxDecoration(
      color: SviriColors.of(context).panel,
      borderRadius: BorderRadius.circular(10),
    ),
    child: Icon(
      Icons.folder_outlined,
      size: size * 0.4,
      color: Theme.of(context).colorScheme.primary,
    ),
  );
}
