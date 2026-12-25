import 'dart:io';
import 'dart:math';

import 'package:flutter/services.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import 'computer_controls.dart';
import 'cover.dart';
import 'library_model.dart';
import 'lyrics_view.dart';
import 'motion.dart';
import 'phone/big_cover.dart';
import 'phone/phone_app.dart';
import 'phone/phone_theme.dart';
import 'phone/player_route.dart';
import 'phone/position.dart';
import 'phone/up_next.dart';
import 'phone_player.dart';
import 'player_bar.dart';
import 'rust/api/player.dart' show PlayerRepeat;
import 'rust/api/library.dart' show TrackRow;
import 'star_rating.dart';
import 'theme.dart';

enum _Panel {
  upNext('Up next', Icons.queue_music),
  lyrics('Lyrics', Icons.lyrics_outlined);

  const _Panel(this.label, this.icon);

  final String label;
  final IconData icon;
}

/// The current song of the phone app: its cover and all controls, or a small player above what is
/// up next or the lyrics.
class NowPlayingPage extends StatefulWidget {
  const NowPlayingPage({super.key, required this.model, required this.player});

  final LibraryModel model;
  final PhonePlayer player;

  @override
  State<NowPlayingPage> createState() => _NowPlayingPageState();
}

class _NowPlayingPageState extends State<NowPlayingPage> with SingleTickerProviderStateMixin {
  _Panel? _panel;

  /// Runs when the page changes between the large cover and a panel. The cover flies to its new place,
  /// and the rest fades in.
  late final _change = AnimationController(vsync: this, duration: Motion.long, value: 1);
  late final _changed = CurvedAnimation(parent: _change, curve: Motion.travel);
  final _page = GlobalKey();
  final _cover = GlobalKey();

  /// Where the cover flies from and to. The second one is known after a frame.
  Rect? _from;
  Rect? _to;

  Rect? _coverPlace() {
    final page = _page.currentContext?.findRenderObject() as RenderBox?;
    final cover = _cover.currentContext?.findRenderObject() as RenderBox?;
    if (page == null || cover == null || !cover.hasSize) return null;
    // Its corners, because it may be drawn smaller than it is.
    return Rect.fromPoints(
      cover.localToGlobal(Offset.zero, ancestor: page),
      cover.localToGlobal(cover.size.bottomRight(Offset.zero), ancestor: page),
    );
  }

  void _show(_Panel? panel) {
    if ((panel == null) == (_panel == null)) return setState(() => _panel = panel);
    final from = _coverPlace();
    setState(() {
      _panel = panel;
      _from = from;
      _to = null;
      _change.value = 0;
    });
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      setState(() => _to = _coverPlace());
      _change.forward();
    });
  }

  @override
  void dispose() {
    _changed.dispose();
    _change.dispose();
    super.dispose();
  }

  late final PhoneApp app = PhoneApp.of(context);
  PhonePlayer get player => widget.player;
  LibraryModel get model => widget.model;

  /// The current song in the library, for its rating and its menu.
  TrackRow? get _row => switch (player.trackId) {
    null => null,
    final id => model.library.rows(ids: Int64List.fromList([id])).firstOrNull,
  };

  void _close() => _panel == null ? Navigator.pop(context) : _show(null);

  @override
  Widget build(BuildContext context) => PopScope(
    canPop: _panel == null,
    onPopInvokedWithResult: (popped, _) {
      if (!popped) _close();
    },
    child: AnnotatedRegion(
      // Burgundy in both themes.
      value: const SystemUiOverlayStyle(
        statusBarColor: Colors.transparent,
        statusBarIconBrightness: Brightness.light,
        systemNavigationBarColor: Colors.transparent,
        systemNavigationBarContrastEnforced: false,
      ),
      child: Scaffold(
        backgroundColor: SviriColors.deep,
        body: SafeArea(
          bottom: false,
          child: ListenableBuilder(
            listenable: Listenable.merge([model, player]),
            builder: (context, _) => Stack(
              key: _page,
              fit: StackFit.expand,
              children: [
                if (_panel case final panel?) _small(context, panel) else _whole(context),
                _flying(),
              ],
            ),
          ),
        ),
      ),
    ),
  );

  /// The cover while it is on its way. The one in its place is not drawn then.
  Widget _flying() => AnimatedBuilder(
    animation: _changed,
    builder: (context, _) {
      final (from, to) = (_from, _to ?? _from);
      if (_change.isCompleted || from == null || to == null) return const SizedBox.shrink();
      final place = Rect.lerp(from, to, _changed.value)!;
      return Stack(
        children: [
          Positioned.fromRect(
            rect: place,
            child: ClipRRect(
              borderRadius: BorderRadius.circular((place.width / 18).clamp(10, 18)),
              child: flyingCover(player.cover),
            ),
          ),
        ],
      );
    },
  );

  Widget _inPlace(Widget cover) => AnimatedBuilder(
    animation: _change,
    builder: (_, child) =>
        Opacity(opacity: _change.isCompleted || _from == null ? 1 : 0, child: child),
    child: Hero(
      tag: coverTag,
      createRectTween: coverWay,
      flightShuttleBuilder: coverFlight(player.cover),
      child: KeyedSubtree(key: _cover, child: cover),
    ),
  );

  /// What is not the cover, and comes in while that flies.
  Widget _arrive(Widget child, {double from = 0}) => FadeTransition(
    opacity: _changed,
    child: from == 0
        ? child
        : SlideTransition(
            position: Tween(begin: Offset(0, from), end: Offset.zero).animate(_changed),
            child: child,
          ),
  );

  Widget _down() => IconButton(
    tooltip: 'Close',
    icon: const Icon(Icons.keyboard_arrow_down_rounded, size: 32, color: onBurgundy),
    onPressed: _close,
  );

  Widget _whole(BuildContext context) => Column(
    children: [
      SizedBox(
        height: 64,
        child: Row(
          children: [
            const SizedBox(width: 6),
            _down(),
            Expanded(child: _source()),
            if (_row case final row?)
              IconButton(
                tooltip: 'Options for ${row.title}',
                icon: const Icon(Icons.more_horiz, color: onBurgundy),
                onPressed: () => app.showSong(row, inPlayer: true),
              )
            else
              const SizedBox(width: 48),
            const SizedBox(width: 6),
          ],
        ),
      ),
      Expanded(
        child: LayoutBuilder(
          builder: (context, space) => Center(
            // A little smaller while nothing plays.
            child: AnimatedScale(
              scale: player.playing ? 1 : 0.88,
              duration: Motion.long,
              curve: Motion.travel,
              child: _inPlace(
                BigCover(
                  library: model.library,
                  track: player.trackId,
                  small: switch (player.cover) {
                    null || '' => null,
                    final path => FileImage(File(path)),
                  },
                  size: max(0, min(space.maxWidth - 56, space.maxHeight - 8)),
                ),
              ),
            ),
          ),
        ),
      ),
      Padding(
        padding: const EdgeInsets.fromLTRB(24, 18, 24, 0),
        child: _arrive(
          Row(
            spacing: 12,
            children: [
              Expanded(child: _names(large: true)),
              if (_row case final row?) _RatingPill(row: row, app: app),
            ],
          ),
        ),
      ),
      Padding(
        padding: const EdgeInsets.fromLTRB(24, 6, 24, 18),
        child: _arrive(PhoneSeekBar(player: player)),
      ),
      Container(
        width: double.infinity,
        decoration: BoxDecoration(
          color: context.playerPanel,
          borderRadius: const BorderRadius.vertical(top: Radius.circular(28)),
        ),
        padding: const EdgeInsets.fromLTRB(14, 18, 14, 0),
        child: SafeArea(
          top: false,
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              _controls(context),
              const SizedBox(height: 22),
              OutputBar(player: player),
              const SizedBox(height: 14),
              _tabs(context),
              const SizedBox(height: 8),
            ],
          ),
        ),
      ),
    ],
  );

  Widget _source() {
    final source = player.source;
    final there = player.computer != null;
    return Column(
      mainAxisAlignment: MainAxisAlignment.center,
      children: [
        Text(
          there ? 'Playing on' : 'Playing from',
          style: const TextStyle(fontSize: 13, color: onBurgundyMuted),
        ),
        Text(
          there
              ? player.computerName
              : source.isEmpty
              ? 'this phone'
              : source,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: const TextStyle(fontSize: 15, fontWeight: FontWeight.w600, color: onBurgundy),
        ),
      ],
    );
  }

  /// The title and the artist.
  Widget _names({required bool large}) {
    final row = _row;
    final artist = player.artist ?? '';
    final folder = row?.folder ?? '';
    final title = Text(
      player.title ?? '',
      maxLines: large ? 2 : 1,
      overflow: TextOverflow.ellipsis,
      style: TextStyle(
        fontSize: large ? 25 : 17,
        height: 1.2,
        fontWeight: large ? FontWeight.w800 : FontWeight.w700,
        letterSpacing: large ? -0.4 : 0,
        color: onBurgundy,
      ),
    );
    final text = player.error ?? (artist.isEmpty ? folder : artist);
    final second = Text(
      text,
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
      style: TextStyle(fontSize: large ? 17 : 14, color: SviriColors.peach),
    );
    return Swap(
      alignment: Alignment.centerLeft,
      child: Column(
        key: ValueKey((player.title, text)),
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          title,
          if (text.isNotEmpty)
            if (large && row != null && player.error == null)
              InkWell(
                onTap: () => artist.isEmpty ? app.openFolderOf(row.id) : app.openArtistOf(row.id),
                child: Padding(
                  padding: const EdgeInsets.symmetric(vertical: 5),
                  child: Row(
                    mainAxisSize: MainAxisSize.min,
                    spacing: 8,
                    children: [
                      if (artist.isEmpty)
                        const Icon(Icons.folder_outlined, size: 18, color: SviriColors.peach),
                      Flexible(child: second),
                    ],
                  ),
                ),
              )
            else
              second,
        ],
      ),
    );
  }

  Widget _controls(BuildContext context) {
    final muted = context.colors.onSurfaceVariant;
    final repeat = player.repeat;
    return Row(
      mainAxisAlignment: MainAxisAlignment.spaceBetween,
      children: [
        IconButton(
          tooltip: player.shuffle ? 'Shuffle is on' : 'Shuffle is off',
          color: player.shuffle ? context.colors.primary : muted,
          isSelected: player.shuffle,
          onPressed: player.toggleShuffle,
          icon: _Dotted(on: player.shuffle, child: const Icon(Icons.shuffle_rounded)),
        ),
        PlayerButtons(player: player, size: 74, gap: 14, stepColor: context.colors.primary),
        IconButton(
          tooltip: switch (repeat) {
            PlayerRepeat.off => 'Repeat is off',
            PlayerRepeat.all => 'Repeats the whole list',
            PlayerRepeat.one => 'Repeats this song',
          },
          color: repeat == PlayerRepeat.off ? muted : context.colors.primary,
          onPressed: player.cycleRepeat,
          icon: _Dotted(
            on: repeat != PlayerRepeat.off,
            child: Icon(
              repeat == PlayerRepeat.one ? Icons.repeat_one_rounded : Icons.repeat_rounded,
            ),
          ),
        ),
      ],
    );
  }

  Widget _tabs(BuildContext context) => Row(
    children: [
      for (final panel in _Panel.values)
        Expanded(
          child: Semantics(
            selected: panel == _panel,
            child: TextButton.icon(
              onPressed: () => _show(panel == _panel ? null : panel),
              style: TextButton.styleFrom(
                minimumSize: const Size.fromHeight(48),
                backgroundColor: panel == _panel ? context.chosen : null,
                foregroundColor: panel == _panel ? context.onChosen : null,
                textStyle: const TextStyle(
                  fontFamily: 'Onest',
                  fontSize: 15,
                  fontWeight: FontWeight.w600,
                ),
              ),
              icon: Icon(panel.icon, size: 20),
              label: Text(panel.label),
            ),
          ),
        ),
    ],
  );

  Widget _small(BuildContext context, _Panel panel) => Column(
    children: [
      SizedBox(
        height: 76,
        child: Row(
          children: [
            const SizedBox(width: 6),
            _down(),
            _inPlace(Cover(path: player.cover, size: 52, radius: 10)),
            const SizedBox(width: 12),
            Expanded(child: _arrive(_names(large: false))),
            _arrive(PlayerButtons(player: player)),
            const SizedBox(width: 6),
          ],
        ),
      ),
      Padding(
        padding: const EdgeInsets.fromLTRB(24, 4, 24, 14),
        child: ClipRRect(
          borderRadius: BorderRadius.circular(2),
          child: ColoredBox(
            color: unplayed,
            child: ProgressLine(player: player),
          ),
        ),
      ),
      Expanded(
        child: _arrive(
          from: 0.12,
          Material(
            color: context.playerPanel,
            borderRadius: const BorderRadius.vertical(top: Radius.circular(28)),
            clipBehavior: Clip.antiAlias,
            child: SafeArea(
              top: false,
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Padding(padding: const EdgeInsets.fromLTRB(14, 14, 14, 6), child: _tabs(context)),
                  Expanded(
                    child: switch (panel) {
                      _Panel.upNext => const UpNext(),
                      _Panel.lyrics => Padding(
                        padding: const EdgeInsets.symmetric(horizontal: 16),
                        child: LyricsView(model: model, player: player, large: true),
                      ),
                    },
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    ],
  );
}

/// A dot below a button that is on, because colour alone is hard to see for some.
class _Dotted extends StatelessWidget {
  const _Dotted({required this.on, required this.child});

  final bool on;
  final Widget child;

  @override
  Widget build(BuildContext context) => Stack(
    clipBehavior: Clip.none,
    alignment: Alignment.bottomCenter,
    children: [
      child,
      if (on)
        Positioned(
          bottom: -7,
          child: Container(
            width: 5,
            height: 5,
            decoration: BoxDecoration(color: context.colors.primary, shape: BoxShape.circle),
          ),
        ),
    ],
  );
}

/// The rating of the current song. A tap opens the stars.
class _RatingPill extends StatelessWidget {
  const _RatingPill({required this.row, required this.app});

  final TrackRow row;
  final PhoneApp app;

  Future<void> _rate(BuildContext context) async {
    final stars = await showDialog<int>(
      context: context,
      builder: (context) => SimpleDialog(
        title: Text('Rate ${row.title}', maxLines: 2, overflow: TextOverflow.ellipsis),
        children: [
          Center(
            child: StarRating(
              stars: row.rating,
              size: 44,
              onRate: (stars) => Navigator.pop(context, stars),
            ),
          ),
          const SizedBox(height: 12),
        ],
      ),
    );
    if (stars != null) await app.rate(Int64List.fromList([row.id]), stars);
  }

  @override
  Widget build(BuildContext context) {
    final rated = row.rating > 0;
    return Semantics(
      label: rated ? 'Rated ${row.rating} of 5 stars' : 'Not rated',
      button: true,
      excludeSemantics: true,
      child: Tooltip(
        message: 'Rate',
        child: Material(
          color: SviriColors.raised,
          shape: const StadiumBorder(),
          clipBehavior: Clip.antiAlias,
          child: InkWell(
            onTap: () => _rate(context),
            child: Container(
              height: 44,
              constraints: const BoxConstraints(minWidth: 48),
              padding: const EdgeInsets.symmetric(horizontal: 14),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                spacing: 7,
                children: [
                  Icon(
                    rated ? Icons.star_rounded : Icons.star_outline_rounded,
                    size: 22,
                    color: SviriColors.peach,
                  ),
                  if (rated)
                    Text(
                      '${row.rating}',
                      style: const TextStyle(
                        fontSize: 16,
                        fontWeight: FontWeight.w700,
                        color: SviriColors.peach,
                      ),
                    ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}
