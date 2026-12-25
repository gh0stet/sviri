import 'dart:math';

import 'package:material_ui/material_ui.dart';

import '../cover.dart';
import '../feedback.dart';
import '../format.dart';
import '../library_model.dart';
import '../playlist_actions.dart';
import '../rust/api/player.dart' show MixFilter, PlayerRepeat;
import '../theme.dart';
import 'desktop_player.dart';

const _rowHeight = 48.0;

/// The user's own queue, and below it what autoplay has picked to go on with.
class QueuePanel extends StatefulWidget {
  const QueuePanel({super.key, required this.model, required this.player});

  final LibraryModel model;
  final DesktopPlayer player;

  @override
  State<QueuePanel> createState() => _QueuePanelState();
}

class _QueuePanelState extends State<QueuePanel> {
  ScrollController? _controller;
  late int? _current = player.queueItem;

  DesktopPlayer get player => widget.player;

  double get _offsetOfCurrent {
    final index = player.queue.indexOf(player.queueItem ?? -1);
    return index < 0 ? 0 : index * _rowHeight;
  }

  /// Starts at the current song, or as close to it as a list of this length can be scrolled in
  /// [height]. What came before it is above.
  ScrollController _scrollIn(double height) => _controller ??= ScrollController(
    initialScrollOffset: min(
      _offsetOfCurrent,
      max(0, player.queue.length * _rowHeight + _leastHeader - height),
    ),
  );

  /// The header of autoplay is at least this high.
  static const _leastHeader = 64.0;

  @override
  void initState() {
    super.initState();
    player.addListener(_followCurrent);
  }

  @override
  void dispose() {
    player.removeListener(_followCurrent);
    _controller?.dispose();
    super.dispose();
  }

  /// Moves on with the song, unless the user has scrolled to something else.
  void _followCurrent() {
    if (player.queueItem == _current) return;
    final before = player.queue.indexOf(_current ?? -1) * _rowHeight;
    _current = player.queueItem;
    final scroll = _controller;
    if (scroll == null || !scroll.hasClients) return;
    final gone = before < 0;
    if (!gone && (scroll.offset - before).abs() > _rowHeight * 1.5) return;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted || !scroll.hasClients) return;
      scroll.animateTo(
        _offsetOfCurrent.clamp(0, scroll.position.maxScrollExtent),
        duration: const Duration(milliseconds: 250),
        curve: Curves.easeOut,
      );
    });
  }

  Future<void> _saveAsPlaylist() => attempt(context, 'save the queue', () async {
    final tracks = await player.queueTracks();
    if (tracks.isEmpty) throw 'None of its songs are in the library';
    if (mounted) await newPlaylist(context, widget.model, tracks: tracks);
  });

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: player,
    builder: (context, _) {
      if (player.queue.isEmpty) {
        return const Center(child: Text('Play something to fill the queue'));
      }
      final own = player.queueInfo.own.clamp(0, player.queue.length);
      return Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _header(context),
          Expanded(
            child: LayoutBuilder(
              builder: (context, constraints) {
                final scroll = _scrollIn(constraints.maxHeight);
                return Scrollbar(
                  controller: scroll,
                  child: ScrollConfiguration(
                    behavior: ScrollConfiguration.of(context).copyWith(scrollbars: false),
                    child: CustomScrollView(
                      controller: scroll,
                      slivers: [
                        SliverReorderableList(
                          itemExtent: _rowHeight,
                          itemCount: own,
                          onReorderItem: (from, to) => player.moveInQueue(player.queue[from], to),
                          proxyDecorator: (child, _, _) => Material(
                            color: Theme.of(context).colorScheme.surfaceContainerHighest,
                            borderRadius: BorderRadius.circular(8),
                            child: child,
                          ),
                          itemBuilder: (context, index) => _QueueRow(
                            key: ValueKey(player.queue[index]),
                            player: player,
                            item: player.queue[index],
                            dragIndex: index,
                          ),
                        ),
                        SliverToBoxAdapter(child: _AutoplayHeader(player: player)),
                        SliverFixedExtentList.builder(
                          itemExtent: _rowHeight,
                          itemCount: player.queue.length - own,
                          itemBuilder: (context, index) => _QueueRow(
                            key: ValueKey(player.queue[own + index]),
                            player: player,
                            item: player.queue[own + index],
                          ),
                        ),
                        const SliverToBoxAdapter(child: SizedBox(height: 12)),
                      ],
                    ),
                  ),
                );
              },
            ),
          ),
        ],
      );
    },
  );

  Widget _header(BuildContext context) {
    final theme = Theme.of(context);
    final info = player.queueInfo;
    return Padding(
      padding: const EdgeInsets.fromLTRB(20, 4, 10, 4),
      child: Row(
        children: [
          Expanded(
            child: Text.rich(
              TextSpan(
                text: info.source.isEmpty
                    ? 'Your queue'
                    : info.mix
                    ? 'Mix from '
                    : 'Playing from ',
                children: [
                  TextSpan(
                    text: info.source,
                    style: TextStyle(
                      color: theme.colorScheme.onSurface,
                      fontWeight: FontWeight.w600,
                    ),
                  ),
                ],
              ),
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.bodySmall!.copyWith(color: theme.colorScheme.onSurfaceVariant),
            ),
          ),
          IconButton(
            tooltip: 'Save the queue as a playlist',
            iconSize: 18,
            icon: const Icon(Icons.playlist_add),
            onPressed: _saveAsPlaylist,
          ),
          IconButton(
            tooltip: 'Clear the queue',
            iconSize: 18,
            icon: const Icon(Icons.delete_outline),
            onPressed: player.clearQueue,
          ),
        ],
      ),
    );
  }
}

/// The switch for autoplay, and what it picks from.
class _AutoplayHeader extends StatelessWidget {
  const _AutoplayHeader({required this.player});

  final DesktopPlayer player;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final info = player.queueInfo;
    final repeats = player.repeat == PlayerRepeat.all;
    final on = player.autoplay && !repeats;
    final nothing = on && player.queue.length <= info.own;
    return Container(
      margin: const EdgeInsets.only(top: 8),
      padding: const EdgeInsets.fromLTRB(20, 12, 14, 8),
      decoration: BoxDecoration(
        border: Border(top: BorderSide(color: theme.colorScheme.outlineVariant)),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        spacing: 8,
        children: [
          Row(
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      'Autoplay',
                      style: theme.textTheme.titleSmall!.copyWith(fontWeight: FontWeight.w600),
                    ),
                    Text(
                      repeats
                          ? 'Off while the whole list repeats'
                          : !on
                          ? 'Music stops at the end of your queue'
                          : nothing
                          ? 'No other songs fit. Try "All".'
                          : 'More like this from your library',
                      style: theme.textTheme.bodySmall!.copyWith(
                        color: theme.colorScheme.onSurfaceVariant,
                      ),
                    ),
                  ],
                ),
              ),
              Semantics(
                label: 'Autoplay',
                child: Switch(value: on, onChanged: repeats ? null : player.setAutoplay),
              ),
            ],
          ),
          if (on)
            Wrap(
              spacing: 6,
              runSpacing: 6,
              children: [
                _chip(context, MixFilter.all, 'All'),
                _chip(context, MixFilter.favourites, 'Favourites'),
                _chip(context, MixFilter.rarelyPlayed, 'Rarely played'),
                if (info.topic.isNotEmpty) _chip(context, MixFilter.similar, info.topic),
              ],
            ),
        ],
      ),
    );
  }

  Widget _chip(BuildContext context, MixFilter filter, String label) {
    final colors = Theme.of(context).colorScheme;
    final selected = player.queueInfo.filter == filter;
    return ChoiceChip(
      label: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 160),
        child: Text(label, maxLines: 1, overflow: TextOverflow.ellipsis),
      ),
      selected: selected,
      showCheckmark: false,
      visualDensity: VisualDensity.compact,
      shape: const StadiumBorder(),
      side: BorderSide(color: selected ? colors.primary : colors.outline),
      backgroundColor: Colors.transparent,
      selectedColor: colors.primary,
      labelStyle: TextStyle(
        fontSize: 12.5,
        fontWeight: FontWeight.w600,
        color: selected ? colors.onPrimary : colors.onSurface,
      ),
      onSelected: (_) => attempt(context, 'pick songs', () => player.setMixFilter(filter)),
    );
  }
}

class _QueueRow extends StatefulWidget {
  const _QueueRow({super.key, required this.player, required this.item, this.dragIndex});

  final DesktopPlayer player;
  final int item;

  /// Its place among the user's own songs. Null for one that autoplay has picked.
  final int? dragIndex;

  @override
  State<_QueueRow> createState() => _QueueRowState();
}

class _QueueRowState extends State<_QueueRow> {
  bool _hovered = false;

  /// The buttons of the row only show below a mouse.
  Future<void> _showMenu(Offset position) => showContextMenu(context, position, [
    menuItem('Play', () => widget.player.jumpTo(widget.item)),
    if (widget.dragIndex == null)
      menuItem('Keep it in your queue', () => widget.player.keepInQueue(widget.item)),
    menuItem(
      widget.dragIndex == null ? 'Not this one' : 'Remove from the queue',
      () => widget.player.removeFromQueue(widget.item),
    ),
  ]);

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final player = widget.player;
    final item = widget.item;
    final track = player.queueRow(item);
    final current = item == player.queueItem;
    final colors = SviriColors.of(context);
    final (ink, muted) = current
        ? (Colors.white, const Color(0xFFFFC9B3))
        : (theme.colorScheme.onSurface, theme.colorScheme.onSurfaceVariant);
    final artist = track == null ? '' : songBy(track);
    Widget action(String tooltip, IconData icon, VoidCallback onPressed) => IconButton(
      tooltip: tooltip,
      iconSize: 18,
      color: muted,
      visualDensity: VisualDensity.compact,
      padding: EdgeInsets.zero,
      constraints: const BoxConstraints.tightFor(width: 32, height: 32),
      icon: Icon(icon),
      onPressed: onPressed,
    );
    return MouseRegion(
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 8),
        child: Material(
          color: current ? colors.playing : Colors.transparent,
          borderRadius: BorderRadius.circular(8),
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            canRequestFocus: false,
            onDoubleTap: () => player.jumpTo(item),
            onSecondaryTapUp: (details) => _showMenu(details.globalPosition),
            child: Row(
              children: [
                SizedBox(
                  width: 36,
                  child: switch (widget.dragIndex) {
                    _ when current => const Icon(
                      Icons.graphic_eq,
                      size: 18,
                      color: SviriColors.peach,
                    ),
                    final index? => ReorderableDragStartListener(
                      index: index,
                      child: MouseRegion(
                        cursor: SystemMouseCursors.grab,
                        child: SizedBox(
                          height: _rowHeight,
                          child: Icon(Icons.drag_handle, size: 16, color: muted),
                        ),
                      ),
                    ),
                    null => Icon(Icons.auto_awesome_outlined, size: 15, color: muted),
                  },
                ),
                Cover(path: track?.cover, size: 36),
                const SizedBox(width: 10),
                Expanded(
                  child: Column(
                    mainAxisAlignment: MainAxisAlignment.center,
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Text(
                        player.queueTitle(item),
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: theme.textTheme.bodyMedium!.copyWith(
                          color: ink,
                          fontWeight: FontWeight.w600,
                        ),
                      ),
                      if (artist.isNotEmpty)
                        Text(
                          artist,
                          maxLines: 1,
                          overflow: TextOverflow.ellipsis,
                          style: theme.textTheme.bodySmall!.copyWith(color: muted),
                        ),
                    ],
                  ),
                ),
                if (_hovered) ...[
                  if (widget.dragIndex == null)
                    action('Keep it in your queue', Icons.add, () => player.keepInQueue(item)),
                  action(
                    widget.dragIndex == null ? 'Not this one' : 'Remove from the queue',
                    Icons.close,
                    () => player.removeFromQueue(item),
                  ),
                  const SizedBox(width: 6),
                ] else if (track != null)
                  Padding(
                    padding: const EdgeInsets.only(left: 8, right: 12),
                    child: Text(
                      formatDuration(Duration(milliseconds: track.durationMs)),
                      style: theme.textTheme.bodySmall!.copyWith(color: muted),
                    ),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
