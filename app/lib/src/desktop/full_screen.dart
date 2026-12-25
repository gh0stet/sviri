import 'dart:async';
import 'dart:math';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../library_model.dart';
import '../seek_bar.dart';
import '../star_rating.dart';
import 'app_window.dart';
import 'cover_color.dart';
import 'desktop_player.dart';
import 'large_cover.dart';
import 'queue_panel.dart';
import 'side_panel.dart';
import 'transport.dart';

/// The current song over the whole screen. The cover and the title stay, and the buttons hide while
/// the mouse rests.
class FullScreen extends StatefulWidget {
  const FullScreen({super.key, required this.model, required this.player, required this.onRate});

  final LibraryModel model;
  final DesktopPlayer player;
  final ValueChanged<int> onRate;

  static Future<void> show(
    BuildContext context, {
    required LibraryModel model,
    required DesktopPlayer player,
    required ValueChanged<int> onRate,
  }) async {
    unawaited(AppWindow.setFullScreen(true));
    await Navigator.push(
      context,
      PageRouteBuilder<void>(
        pageBuilder: (_, _, _) => FullScreen(model: model, player: player, onRate: onRate),
        transitionDuration: const Duration(milliseconds: 150),
        reverseTransitionDuration: Duration.zero,
        transitionsBuilder: (_, animation, _, child) =>
            FadeTransition(opacity: animation, child: child),
      ),
    );
    await AppWindow.setFullScreen(false);
  }

  @override
  State<FullScreen> createState() => _FullScreenState();
}

class _FullScreenState extends State<FullScreen> {
  static const _rest = Duration(seconds: 3);

  final _focus = FocusNode();
  Timer? _idle;
  bool _controls = true;
  Offset? _mouse;
  SidePanelTab? _tab;

  String? _cover;
  Color? _color;
  ThemeData? _base;
  ThemeData? _theme;

  DesktopPlayer get player => widget.player;

  @override
  void initState() {
    super.initState();
    player.addListener(_onPlayer);
    _onPlayer();
    _wake();
  }

  @override
  void dispose() {
    player.removeListener(_onPlayer);
    _idle?.cancel();
    _focus.dispose();
    super.dispose();
  }

  /// Keeps the old colour until the new one is known.
  Future<void> _onPlayer() async {
    final cover = player.cover ?? '';
    if (cover == _cover) return;
    _cover = cover;
    final color = cover.isEmpty ? null : await colorOfCover(cover);
    if (!mounted || cover != _cover) return;
    setState(() {
      _color = color;
      _theme = null;
    });
  }

  void _wake() {
    _idle?.cancel();
    _idle = Timer(_rest, () => setState(() => _controls = false));
    if (!_controls) setState(() => _controls = true);
  }

  void _onMouse(PointerEvent event) {
    // A window that appears below the mouse reports it without any movement.
    if (event.position == _mouse) return;
    _mouse = event.position;
    _wake();
  }

  void _close() => Navigator.pop(context);

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (event is KeyUpEvent) return KeyEventResult.ignored;
    _wake();
    final control = HardwareKeyboard.instance.isControlPressed;
    final action = switch (event.logicalKey) {
      LogicalKeyboardKey.escape || LogicalKeyboardKey.f11 => event is KeyDownEvent ? _close : null,
      LogicalKeyboardKey.space when _focus.hasPrimaryFocus => player.toggle,
      LogicalKeyboardKey.arrowRight when control => player.next,
      LogicalKeyboardKey.arrowLeft when control => player.previous,
      LogicalKeyboardKey.arrowUp when control => () => player.setVolume(player.volume + 5),
      LogicalKeyboardKey.arrowDown when control => () => player.setVolume(player.volume - 5),
      _ => null,
    };
    if (action == null) return KeyEventResult.ignored;
    action();
    return KeyEventResult.handled;
  }

  void _toggleTab(SidePanelTab tab) => setState(() => _tab = _tab == tab ? null : tab);

  @override
  Widget build(BuildContext context) {
    final base = Theme.of(context);
    if (_theme == null || _base != base) {
      _base = base;
      _theme = coverTheme(base, _color);
    }
    return Theme(
      data: _theme!,
      child: Focus(
        focusNode: _focus,
        autofocus: true,
        onKeyEvent: _onKey,
        child: Listener(
          onPointerDown: (_) => _wake(),
          onPointerHover: _onMouse,
          onPointerMove: _onMouse,
          onPointerSignal: (_) => _wake(),
          child: MouseRegion(
            cursor: _controls ? MouseCursor.defer : SystemMouseCursors.none,
            child: Scaffold(
              body: Padding(
                padding: const EdgeInsets.fromLTRB(40, 20, 40, 20),
                child: Column(
                  children: [
                    _fading(SizedBox(height: 48, child: _top())),
                    const SizedBox(height: 16),
                    Expanded(child: _middle()),
                    const SizedBox(height: 12),
                    _fading(SizedBox(height: 32, child: SeekBar(player: player, padding: 0))),
                    const SizedBox(height: 4),
                    _fading(SizedBox(height: 72, child: _bottom())),
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _fading(Widget child) => IgnorePointer(
    ignoring: !_controls,
    child: AnimatedOpacity(
      opacity: _controls ? 1 : 0,
      duration: const Duration(milliseconds: 200),
      child: child,
    ),
  );

  Widget _top() => ListenableBuilder(
    listenable: player,
    builder: (context, _) {
      final theme = Theme.of(context);
      final colors = theme.colorScheme;
      final info = player.queueInfo;
      return Row(
        children: [
          Expanded(
            child: Text(
              // The queue says so itself.
              info.source.isEmpty || _tab == SidePanelTab.queue
                  ? ''
                  : '${info.mix ? 'Mix from' : 'Playing from'} ${info.source}',
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.bodyMedium!.copyWith(color: colors.onSurfaceVariant),
            ),
          ),
          TextButton.icon(
            style: TextButton.styleFrom(
              backgroundColor: colors.surfaceContainerHighest,
              foregroundColor: colors.primary,
              padding: const EdgeInsets.symmetric(horizontal: 16, vertical: 14),
            ),
            onPressed: _close,
            icon: const Icon(Icons.fullscreen_exit),
            label: Row(
              spacing: 10,
              children: [
                const Text('Exit full screen'),
                Text('Esc', style: TextStyle(color: colors.onSurfaceVariant, fontSize: 12)),
              ],
            ),
          ),
        ],
      );
    },
  );

  Widget _middle() => LayoutBuilder(
    builder: (context, constraints) {
      final size = max(80.0, min(constraints.maxWidth * 0.47, constraints.maxHeight));
      return Row(
        mainAxisAlignment: MainAxisAlignment.center,
        children: [
          GestureDetector(
            onDoubleTap: _close,
            child: LargeCover(player: player, size: size),
          ),
          const SizedBox(width: 56),
          Expanded(
            child: SizedBox(
              height: size,
              child: Column(
                mainAxisAlignment: _tab == null
                    ? MainAxisAlignment.center
                    : MainAxisAlignment.start,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  _title(large: _tab == null),
                  if (_tab case final tab?) ...[
                    const SizedBox(height: 8),
                    Expanded(
                      child: Material(
                        type: MaterialType.transparency,
                        child: switch (tab) {
                          SidePanelTab.queue => QueuePanel(model: widget.model, player: player),
                          SidePanelTab.lyrics => LyricsPanel(model: widget.model, player: player),
                        },
                      ),
                    ),
                  ],
                ],
              ),
            ),
          ),
        ],
      );
    },
  );

  Widget _title({required bool large}) => ListenableBuilder(
    listenable: player,
    builder: (context, _) {
      final theme = Theme.of(context);
      final width = MediaQuery.sizeOf(context).width;
      final track = player.track;
      return Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        spacing: large ? 12 : 2,
        children: [
          Text(
            player.title ?? 'Nothing is playing',
            maxLines: large ? 3 : 1,
            overflow: TextOverflow.ellipsis,
            style: theme.textTheme.displayMedium!.copyWith(
              fontSize: large ? (width / 26).clamp(32, 72) : 26,
              fontWeight: FontWeight.w800,
              height: 1.15,
              color: theme.colorScheme.onSurface,
            ),
          ),
          if (player.artistOrFolder case final artist when artist.isNotEmpty)
            Text(
              artist,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.titleLarge!.copyWith(
                fontSize: large ? (width / 58).clamp(18, 32) : 16,
                color: theme.colorScheme.primary,
              ),
            ),
          if (large && track != null && track.album.isNotEmpty)
            Text(
              track.album,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.titleMedium!.copyWith(
                color: theme.colorScheme.onSurfaceVariant,
              ),
            ),
          if (large && player.trackId != null)
            _fading(StarRating(stars: track!.rating, size: 26, onRate: widget.onRate)),
        ],
      );
    },
  );

  Widget _bottom() => Row(
    children: [
      Expanded(
        child: Align(
          alignment: Alignment.centerLeft,
          child: PanelTabs(tab: _tab, onTab: _toggleTab),
        ),
      ),
      Transport(player: player, large: true),
      Expanded(
        child: Align(
          alignment: Alignment.centerRight,
          child: VolumeControl(player: player, width: 140),
        ),
      ),
    ],
  );
}
