import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../feedback.dart';
import '../library_model.dart';
import '../rust/api/library.dart';
import '../track_list.dart';
import 'cards.dart';
import 'offline_banner.dart';
import 'parts.dart';
import 'phone_app.dart';
import 'phone_theme.dart';
import 'songs_page.dart';

enum _GroupOrder { name, artist, year }

/// All songs, albums and artists.
class LibraryTab extends StatefulWidget {
  const LibraryTab({super.key, required this.controller});

  /// Of the list of songs, which the scroll test moves.
  final ScrollController controller;

  @override
  State<LibraryTab> createState() => _LibraryTabState();
}

class _LibraryTabState extends State<LibraryTab> {
  late final PhoneApp app = PhoneApp.of(context);

  /// Stays while a playlist is open in the other tab.
  LibraryView _view = LibraryView.songs;
  _GroupOrder _albums = _GroupOrder.name;

  LibraryModel get model => app.model;

  @override
  void initState() {
    super.initState();
    app.tab.addListener(_onTab);
    model.addListener(_onModel);
  }

  @override
  void dispose() {
    app.tab.removeListener(_onTab);
    model.removeListener(_onModel);
    super.dispose();
  }

  void _onTab() {
    if (app.tab.value == PhoneTab.library && model.view == LibraryView.playlist) {
      model.show(_view);
    }
  }

  void _onModel() {
    if (model.view != LibraryView.playlist) _view = model.view;
  }

  void _toTop() {
    if (widget.controller.hasClients) widget.controller.jumpTo(0);
  }

  void _show(LibraryView view) {
    if (app.selection.active && app.selection.target == null) app.selection.end();
    model.show(view);
  }

  @override
  Widget build(BuildContext context) => Material(
    color: context.colors.surface,
    child: SafeArea(
      bottom: false,
      child: ListenableBuilder(
        listenable: Listenable.merge([model, app.selection, app.link]),
        builder: (context, _) {
          final songs = model.view == LibraryView.songs;
          final picking = app.selection.active;
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              TabHeader(title: 'Library', keys: songs ? () => model.keys : null),
              const OfflineBanner(),
              if (!picking)
                Choices(
                  value: _view,
                  choices: const {
                    LibraryView.songs: 'Songs',
                    LibraryView.albums: 'Albums',
                    LibraryView.artists: 'Artists',
                  },
                  onChanged: _show,
                ),
              if (!picking || app.selection.target != null) _countAndOrder(),
              Expanded(child: _content()),
            ],
          );
        },
      ),
    ),
  );

  Widget _countAndOrder() {
    final groups = model.groups.length;
    final count = switch (_view) {
      _ when !model.settled => '',
      LibraryView.albums => groups == 1 ? '1 album' : '$groups albums',
      LibraryView.artists => groups == 1 ? '1 artist' : '$groups artists',
      _ => countSongs(model.length),
    };
    return Container(
      constraints: const BoxConstraints(minHeight: 48),
      padding: const EdgeInsets.only(left: 20, right: 8),
      child: Row(
        children: [
          Expanded(
            child: Text(
              count,
              maxLines: 1,
              style: TextStyle(fontSize: 14, color: context.colors.onSurfaceVariant),
            ),
          ),
          if (app.link.paired || model.phoneOnly)
            Semantics(
              toggled: model.phoneOnly,
              child: TextButton.icon(
                style: model.phoneOnly
                    ? TextButton.styleFrom(
                        backgroundColor: context.chosen,
                        foregroundColor: context.onChosen,
                      )
                    : null,
                onPressed: () {
                  model.setPhoneOnly(!model.phoneOnly);
                  _toTop();
                },
                icon: const Icon(Icons.smartphone_rounded, size: 18),
                label: const Text('On this phone'),
              ),
            ),
          if (_view == LibraryView.songs)
            _OrderMenu(
              value: model.order,
              choices: const {
                TrackOrder.title: 'Title',
                TrackOrder.artist: 'Artist',
                TrackOrder.album: 'Album',
                TrackOrder.recentlyAdded: 'Recently added',
              },
              onChanged: (order) {
                model.setOrder(order);
                _toTop();
              },
            )
          else if (_view == LibraryView.albums)
            _OrderMenu(
              value: _albums,
              choices: const {
                _GroupOrder.name: 'Title',
                _GroupOrder.artist: 'Artist',
                _GroupOrder.year: 'Newest',
              },
              onChanged: (order) => setState(() => _albums = order),
            ),
        ],
      ),
    );
  }

  Widget _content() {
    // Nobody sees it, and the model may hold the songs of a playlist.
    if (!model.settled || model.view == LibraryView.playlist) return const SizedBox.shrink();
    return switch (model.view) {
      LibraryView.albums => _albumGrid(),
      LibraryView.artists => _artistList(),
      _ => _songList(),
    };
  }

  Widget _songList() {
    if (model.length == 0) {
      return Empty(model.phoneOnly ? 'No songs on this phone' : 'No songs yet');
    }
    final picking = app.selection.active;
    // Test tracks belong to another library, where nothing can be done with them.
    final real = !model.showsTestLibrary;
    return TrackList(
      model: model,
      controller: widget.controller,
      onTap: (index) =>
          picking ? app.selection.toggle(model.keys[index]) : app.player.playFrom(model, index),
      onLongPress: real && !picking ? (index) => app.selection.start(key: model.keys[index]) : null,
      onMore: real
          ? (index) {
              if (model.row(index) case final track?) app.showSong(track);
            }
          : null,
      isSelected: picking ? (index) => app.selection.contains(model.keys[index]) : null,
    );
  }

  Widget _albumGrid() {
    final albums = [for (final group in model.groups) group.album!];
    if (albums.isEmpty) return const Empty('No song here names an album');
    int byArtist(Album a, Album b) =>
        (a.artist ?? '').toLowerCase().compareTo((b.artist ?? '').toLowerCase());
    switch (_albums) {
      case _GroupOrder.name: // The library sorts them by title.
        break;
      case _GroupOrder.artist:
        albums.sort(byArtist);
      case _GroupOrder.year:
        albums.sort((a, b) => (b.year ?? 0).compareTo(a.year ?? 0));
    }
    return CustomScrollView(
      key: const PageStorageKey('albums'),
      slivers: [
        CardGrid(
          count: albums.length,
          card: (index, size) {
            final album = albums[index];
            return CoverCard(
              cover: album.cover,
              title: album.title,
              subtitle: album.artist ?? 'Various artists',
              size: size,
              onTap: () => app.openPage(AlbumPage(album: album, from: 'Albums')),
            );
          },
        ),
      ],
    );
  }

  Widget _artistList() {
    final artists = [for (final group in model.groups) group.artist!];
    if (artists.isEmpty) return const Empty('No song here names an artist');
    return ListView.builder(
      key: const PageStorageKey('artists'),
      itemExtent: 71,
      itemCount: artists.length,
      itemBuilder: (_, index) {
        final artist = artists[index];
        final albums = artist.albumCount;
        return ItemTile(
          height: 71,
          leading: Cover(path: artist.cover, size: 52, radius: 26),
          title: artist.name,
          subtitle: albums == 0
              ? countSongs(artist.trackIds.length)
              : albums == 1
              ? '1 album'
              : '$albums albums',
          onTap: () => app.openPage(ArtistPage(artist: artist, from: 'Artists')),
        );
      },
    );
  }
}

/// Says why there is nothing.
class Empty extends StatelessWidget {
  const Empty(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => Center(
    child: Padding(
      padding: const EdgeInsets.all(32),
      child: Text(
        text,
        textAlign: TextAlign.center,
        style: TextStyle(fontSize: 16, color: context.colors.onSurfaceVariant),
      ),
    ),
  );
}

class _OrderMenu<T> extends StatelessWidget {
  const _OrderMenu({required this.value, required this.choices, required this.onChanged});

  final T value;
  final Map<T, String> choices;
  final ValueChanged<T> onChanged;

  @override
  Widget build(BuildContext context) => PopupMenuButton<T>(
    tooltip: 'Sort',
    initialValue: value,
    onSelected: onChanged,
    itemBuilder: (_) => [
      for (final MapEntry(:key, value: name) in choices.entries)
        PopupMenuItem(value: key, child: Text(name)),
    ],
    child: Container(
      height: 48,
      padding: const EdgeInsets.symmetric(horizontal: 12),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        spacing: 7,
        children: [
          Icon(Icons.swap_vert, size: 18, color: context.colors.primary),
          Text(
            choices[value]!,
            style: TextStyle(
              fontSize: 14.5,
              fontWeight: FontWeight.w600,
              color: context.colors.primary,
            ),
          ),
        ],
      ),
    ),
  );
}
