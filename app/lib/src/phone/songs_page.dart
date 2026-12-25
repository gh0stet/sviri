import 'dart:async';

import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../feedback.dart';
import '../motion.dart';
import '../rust/api/discover.dart';
import '../rust/api/library.dart';
import '../rust/api/playlists.dart';
import 'cards.dart';
import 'parts.dart';
import 'phone_app.dart';
import 'phone_theme.dart';
import 'song_tile.dart';

Future<Album?> albumWith(MusicLibrary library, int track) async =>
    (await library.albums()).where((album) => album.trackIds.inner.contains(track)).firstOrNull;

Future<Artist?> artistWith(MusicLibrary library, int track) async =>
    (await library.artists()).where((artist) => artist.trackIds.inner.contains(track)).firstOrNull;

/// The first of [find] that still knows one of [tracks], after the library has changed.
Future<T?> _again<T>(Int64List tracks, Future<T?> Function(int track) find) async {
  for (final track in tracks.inner.take(20)) {
    final found = await find(track);
    if (found != null) return found;
  }
  return null;
}

/// Keeps what a page shows up to date with the library.
abstract class LibraryPageState<W extends StatefulWidget, D> extends State<W> {
  D? data;
  int _loads = 0;
  bool _failed = false;

  late final PhoneApp app = PhoneApp.of(context);

  /// What is on the page now. Null if it no longer exists.
  Future<D?> load();
  Widget page(BuildContext context, D data);

  /// Where the page leads back to while there is nothing on it.
  String get backLabel;

  @override
  void initState() {
    super.initState();
    app.model.addListener(refresh);
    unawaited(refresh());
  }

  @override
  void dispose() {
    app.model.removeListener(refresh);
    super.dispose();
  }

  Future<void> refresh() async {
    final load = ++_loads;
    D? next;
    try {
      next = await this.load();
    } on Object {
      next = null;
    }
    // A slower, older answer must not replace a newer one.
    if (!mounted || load != _loads) return;
    setState(() {
      data = next;
      _failed = next == null;
    });
  }

  @override
  Widget build(BuildContext context) => Material(
    color: context.colors.surface,
    child: SafeArea(
      bottom: false,
      child: switch (data) {
        final D data? => FadeIn(child: page(context, data)),
        _ => Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            BackHeader(label: backLabel),
            if (_failed)
              const Expanded(child: Center(child: Text('This is no longer in your library'))),
          ],
        ),
      },
    ),
  );
}

/// The buttons to play [ids] and to download what is only on the computer.
class SongsButtons extends StatelessWidget {
  const SongsButtons({
    super.key,
    required this.ids,
    required this.source,
    required this.elsewhere,
    this.playlist,
  });

  final Int64List ids;
  final String source;

  /// The one that the songs are from.
  final Playlist? playlist;

  /// Some of them are only on the computer.
  final bool elsewhere;

  @override
  Widget build(BuildContext context) {
    final app = PhoneApp.of(context);
    return PlayButtons(
      onPlay: ids.isEmpty
          ? null
          : () => app.player.playSongs(ids, 0, source: source, all: true, playlist: playlist),
      onShuffle: ids.isEmpty
          ? null
          : () => app.player.shuffleSongs(ids, source: source, playlist: playlist),
      onDownload: elsewhere ? () => app.download(ids) : null,
    );
  }
}

Future<bool> _anyElsewhere(PhoneApp app, Int64List ids) async =>
    (await app.library.playableOffline(ids: ids)).length < ids.length;

String _minutes(Iterable<TrackRow> rows) {
  final minutes = rows.fold(0, (sum, row) => sum + row.durationMs) ~/ 60000;
  return minutes < 60 ? '$minutes min' : '${minutes ~/ 60} h ${minutes % 60} min';
}

class AlbumPage extends StatefulWidget {
  const AlbumPage({super.key, required this.album, this.from = 'Back'});

  final Album album;
  final String from;

  @override
  State<AlbumPage> createState() => _AlbumPageState();
}

typedef _AlbumData = ({Album album, SongRows rows, bool elsewhere});

class _AlbumPageState extends LibraryPageState<AlbumPage, _AlbumData> {
  @override
  String get backLabel => widget.from;

  @override
  Future<_AlbumData?> load() async {
    final before = data?.album ?? widget.album;
    final album = await _again(before.trackIds, (track) => albumWith(app.library, track));
    if (album == null) return null;
    return (
      album: album,
      rows: SongRows(app.library, album.trackIds),
      elsewhere: await _anyElsewhere(app, album.trackIds),
    );
  }

  @override
  Widget page(BuildContext context, _AlbumData data) {
    final (:album, :rows, :elsewhere) = data;
    final muted = context.colors.onSurfaceVariant;
    return CustomScrollView(
      slivers: [
        SliverToBoxAdapter(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              BackHeader(label: widget.from, keys: () => album.trackIds.inner),
              Padding(
                padding: const EdgeInsets.fromLTRB(20, 4, 20, 18),
                child: Row(
                  spacing: 18,
                  children: [
                    Cover(path: album.cover, size: 148, radius: 14),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            album.title,
                            maxLines: 3,
                            overflow: TextOverflow.ellipsis,
                            style: const TextStyle(
                              fontSize: 24,
                              height: 1.2,
                              fontWeight: FontWeight.w800,
                              letterSpacing: -0.4,
                            ),
                          ),
                          if (album.artist case final artist? when artist.isNotEmpty)
                            InkWell(
                              onTap: () => app.openArtistOf(album.trackIds.inner.first),
                              child: Padding(
                                padding: const EdgeInsets.symmetric(vertical: 10),
                                child: Text(
                                  artist,
                                  maxLines: 1,
                                  overflow: TextOverflow.ellipsis,
                                  style: TextStyle(
                                    fontSize: 16,
                                    fontWeight: FontWeight.w600,
                                    color: context.colors.primary,
                                  ),
                                ),
                              ),
                            )
                          else
                            Padding(
                              padding: const EdgeInsets.symmetric(vertical: 10),
                              child: Text('Various artists', style: TextStyle(color: muted)),
                            ),
                          Text(
                            [
                              if (album.year case final year?) '$year · ',
                              '${countSongs(rows.length)}, ${_minutes(rows.all)}',
                            ].join(),
                            style: TextStyle(fontSize: 14, color: muted),
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
              ),
              SongsButtons(ids: album.trackIds, source: album.title, elsewhere: elsewhere),
              const Divider(),
            ],
          ),
        ),
        SongSliver(
          rows: rows,
          source: album.title,
          numbered: true,
          // Only a compilation has to say who each song is by.
          subtitle: album.artist == null ? (track) => track.artist : null,
        ),
        const SliverToBoxAdapter(child: SizedBox(height: 16)),
      ],
    );
  }
}

class ArtistPage extends StatefulWidget {
  const ArtistPage({super.key, required this.artist, this.from = 'Back'});

  final Artist artist;
  final String from;

  @override
  State<ArtistPage> createState() => _ArtistPageState();
}

typedef _ArtistData = ({
  Artist artist,
  List<Album> albums,
  SongRows mostPlayed,
  SongRows rows,
  bool elsewhere,
});

class _ArtistPageState extends LibraryPageState<ArtistPage, _ArtistData> {
  static const _mostPlayed = 5;

  @override
  String get backLabel => widget.from;

  @override
  Future<_ArtistData?> load() async {
    final before = data?.artist ?? widget.artist;
    final artist = await _again(before.trackIds, (track) => artistWith(app.library, track));
    if (artist == null) return null;
    final own = artist.trackIds.inner.toSet();
    final albums = [
      for (final album in await app.library.albums())
        if (album.artist != null && album.trackIds.inner.every(own.contains)) album,
    ]..sort((a, b) => (b.year ?? 0).compareTo(a.year ?? 0));
    final rows = SongRows(app.library, artist.trackIds);
    final played = [
      for (final row in rows.all)
        if (row.playCount > 0) row,
    ]..sort((a, b) => b.playCount.compareTo(a.playCount));
    return (
      artist: artist,
      albums: albums,
      mostPlayed: SongRows(
        app.library,
        Int64List.fromList([for (final row in played.take(_mostPlayed)) row.id]),
      ),
      rows: rows,
      elsewhere: await _anyElsewhere(app, artist.trackIds),
    );
  }

  @override
  Widget page(BuildContext context, _ArtistData data) {
    final (:artist, :albums, :mostPlayed, :rows, :elsewhere) = data;
    return CustomScrollView(
      slivers: [
        SliverToBoxAdapter(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              BackHeader(label: widget.from, keys: () => artist.trackIds.inner),
              _TitleAndCount(
                title: artist.name,
                text: [
                  if (albums.isNotEmpty) albums.length == 1 ? '1 album' : '${albums.length} albums',
                  countSongs(rows.length),
                ].join(', '),
              ),
              SongsButtons(ids: artist.trackIds, source: artist.name, elsewhere: elsewhere),
              if (albums.isNotEmpty) ...[
                const SectionTitle('Albums'),
                CardRow(
                  children: [
                    for (final album in albums)
                      CoverCard(
                        cover: album.cover,
                        title: album.title,
                        subtitle: countSongs(album.trackIds.length),
                        onTap: () => app.openPage(AlbumPage(album: album, from: artist.name)),
                      ),
                  ],
                ),
              ],
              if (mostPlayed.length > 0) const SectionTitle('Most played'),
            ],
          ),
        ),
        SongSliver(
          rows: mostPlayed,
          source: artist.name,
          playIds: artist.trackIds,
          subtitle: (track) => track.playCount == 1 ? '1 play' : '${track.playCount} plays',
        ),
        const SliverToBoxAdapter(child: SectionTitle('All songs')),
        SongSliver(
          rows: rows,
          source: artist.name,
          subtitle: (track) => track.album.isEmpty ? track.folder : track.album,
        ),
        const SliverToBoxAdapter(child: SizedBox(height: 16)),
      ],
    );
  }
}

class _TitleAndCount extends StatelessWidget {
  const _TitleAndCount({required this.title, required this.text, this.icon});

  final String title;
  final String text;
  final IconData? icon;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(20, 4, 20, 16),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      spacing: 4,
      children: [
        PageTitle(title),
        Row(
          spacing: 8,
          children: [
            if (icon != null) Icon(icon, size: 18, color: context.colors.onSurfaceVariant),
            Expanded(
              child: Text(
                text,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(fontSize: 15, color: context.colors.onSurfaceVariant),
              ),
            ),
          ],
        ),
      ],
    ),
  );
}

class FolderPage extends StatefulWidget {
  const FolderPage({super.key, required this.folder, this.from = 'Back'});

  final SongFolder folder;
  final String from;

  @override
  State<FolderPage> createState() => _FolderPageState();
}

typedef _FolderData = ({List<SongFolder> folders, SongRows rows, Int64List all, bool elsewhere});

class _FolderPageState extends LibraryPageState<FolderPage, _FolderData> {
  @override
  String get backLabel => widget.from;

  @override
  Future<_FolderData?> load() async {
    final SongFolder(:onComputer, :path) = widget.folder;
    final inside = await app.library.songsInFolder(onComputer: onComputer, path: path);
    final all = inside.folders.isEmpty
        ? inside.trackIds
        : await app.library.allSongsInFolder(onComputer: onComputer, path: path);
    if (all.isEmpty) return null;
    return (
      folders: inside.folders,
      rows: SongRows(app.library, inside.trackIds),
      all: all,
      elsewhere: await _anyElsewhere(app, all),
    );
  }

  @override
  Widget page(BuildContext context, _FolderData data) {
    final (:folders, :rows, :all, :elsewhere) = data;
    final SongFolder(:name, :onComputer) = widget.folder;
    final place = onComputer ? 'On ${app.player.computerName}' : 'On this phone';
    return CustomScrollView(
      slivers: [
        SliverToBoxAdapter(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              BackHeader(label: widget.from, keys: () => rows.ids.inner),
              _TitleAndCount(
                title: name,
                text: '$place, ${countSongs(all.length)}',
                icon: onComputer ? Icons.laptop_rounded : Icons.smartphone_rounded,
              ),
              SongsButtons(ids: all, source: name, elsewhere: elsewhere),
              const Divider(),
              for (final folder in folders)
                FolderTile(
                  folder: folder,
                  onTap: () => app.openPage(FolderPage(folder: folder, from: name)),
                ),
            ],
          ),
        ),
        // With their artists, because a folder can hold anything.
        SongSliver(rows: rows, source: name, subtitle: (track) => track.artist),
        const SliverToBoxAdapter(child: SizedBox(height: 16)),
      ],
    );
  }
}

class FolderTile extends StatelessWidget {
  const FolderTile({super.key, required this.folder, required this.onTap});

  final SongFolder folder;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) => ItemTile(
    leading: Icon(Icons.folder_outlined, color: context.colors.primary),
    title: folder.name,
    subtitle: [
      countSongs(folder.trackCount),
      if (folder.folderCount == 1)
        '1 folder'
      else if (folder.folderCount > 1)
        '${folder.folderCount} folders',
    ].join(', '),
    onTap: onTap,
  );
}
