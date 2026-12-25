import 'dart:async';
import 'dart:io' show File;

import 'package:flutter/services.dart' show SystemNavigator;
import 'package:flutter_rust_bridge/flutter_rust_bridge.dart' show Int64List;
import 'package:material_ui/material_ui.dart';

import 'feedback.dart';
import 'library_model.dart';
import 'motion.dart';
import 'phone/first_start.dart';
import 'phone/folders_tab.dart';
import 'phone/home_tab.dart';
import 'phone/library_tab.dart';
import 'phone/only_there.dart';
import 'phone/phone_app.dart';
import 'phone/volume_keys.dart';
import 'phone/phone_theme.dart';
import 'phone/playlists_tab.dart';
import 'phone_link.dart';
import 'phone_player.dart';
import 'platform.dart';
import 'player_bar.dart';
import 'playlist_actions.dart';
import 'scroll_test.dart';
import 'selection_bar.dart';
import 'settings.dart';

/// The phone app: four tabs with pages of their own, and the current song above them.
class HomePage extends StatefulWidget {
  const HomePage({
    super.key,
    required this.model,
    required this.player,
    required this.link,
    required this.settings,
  });

  final LibraryModel model;
  final PhonePlayer player;
  final PhoneLink link;
  final Settings settings;

  @override
  State<HomePage> createState() => _HomePageState();
}

class _HomePageState extends State<HomePage> {
  final _scroll = ScrollController();
  late final _app = PhoneApp(
    model: widget.model,
    player: widget.player,
    link: widget.link,
    settings: widget.settings,
    onScrollTest: _scrollTest,
  )..context = context;
  late final StreamSubscription<String> _notices;
  late final StreamSubscription<OnlyThere> _questions;

  /// A tab is built when it is first shown.
  final _seen = {PhoneTab.home};
  int? _shownPlaylist;

  LibraryModel get model => widget.model;

  @override
  void initState() {
    super.initState();
    _notices = widget.player.notices.listen((text) {
      if (mounted) notify(context, text);
    });
    _questions = widget.player.questions.listen((song) {
      if (mounted) unawaited(showOnlyThere(context, widget.player, song));
    });
    _app.tab.addListener(_onTab);
    model.addListener(_onModel);
    unawaited(model.loadPlaylists());
    unawaited(_finishScan());
    unawaited(_finishEdits());
  }

  @override
  void dispose() {
    unawaited(_notices.cancel());
    unawaited(_questions.cancel());
    model.removeListener(_onModel);
    _app.dispose();
    _scroll.dispose();
    super.dispose();
  }

  void _onTab() => setState(() => _seen.add(_app.tab.value));

  void _onModel() {
    final playlist = model.playlist?.id;
    if (playlist == _shownPlaylist) return;
    _shownPlaylist = playlist;
    // The places that were picked belong to the playlist from before.
    if (_app.selection.inPlaylist) _app.selection.end();
    // A new playlist opens on its own.
    if (playlist != null) _app.tab.value = PhoneTab.playlists;
  }

  Future<void> _finishScan() async {
    final code = await Platform.missedCode();
    if (code != null && mounted) _app.openSync(code: code);
  }

  /// Repairs songs whose edit was cut short because the app was closed or the phone died.
  Future<void> _finishEdits() async {
    final library = model.library;
    final songs = await library.queueItems(ids: await library.interruptedEdits());
    final broken = [
      for (final (i, id) in songs.ids.inner.indexed)
        // It may be on a memory card that is not there now.
        if (await File(songs.paths[i]).exists()) (id, songs.titles[i]),
    ];
    if (broken.isEmpty || !mounted) return;
    final repair = await showDialog<bool>(
      context: context,
      builder: (context) => AlertDialog(
        title: const Text('Repair your music?'),
        content: Text(
          'The app was stopped while it saved the tags of '
          '${broken.map((song) => song.$2).join(', ')}. This can stop the music from playing. '
          'There is a backup from before the edit.',
        ),
        actions: [
          TextButton(onPressed: () => Navigator.pop(context, false), child: const Text('Not now')),
          FilledButton(onPressed: () => Navigator.pop(context, true), child: const Text('Repair')),
        ],
      ),
    );
    if (!(repair ?? false) || !mounted) return;
    await attempt(context, 'repair the music', () async {
      final tracks = Int64List.fromList([for (final (id, _) in broken) id]);
      if (!await widget.player.prepareEdits(tracks)) return;
      try {
        for (final (id, _) in broken) {
          await widget.player.here.repair(id);
        }
      } finally {
        await widget.player.finishEdits(tracks);
        await model.reload();
      }
      if (mounted) notify(context, 'Your music is repaired');
    });
  }

  /// Leads back step by step: picking songs, a page, a playlist, another tab, the app.
  Future<void> _back() async {
    final navigator = _app.navigators[_app.tab.value]!.currentState;
    final selection = _app.selection;
    // Songs stay picked across a search.
    if (selection.active && !_app.searching) {
      return _app.endSelection();
    }
    if (navigator != null && await navigator.maybePop()) return;
    if (_app.tab.value == PhoneTab.playlists && model.playlist != null) {
      return model.show(LibraryView.songs);
    }
    if (_app.tab.value != PhoneTab.home) return _app.showTab(PhoneTab.home);
    await SystemNavigator.pop();
  }

  /// Does something with the picked songs, which are then no longer picked.
  Future<void> _withSelection(Future<void> Function(Int64List tracks) action) async {
    final tracks = _app.selection.tracks(model);
    await action(tracks);
    _app.selection.end();
  }

  @override
  Widget build(BuildContext context) => PhoneScope(
    app: _app,
    child: PopScope(
      canPop: false,
      onPopInvokedWithResult: (popped, _) {
        if (!popped) unawaited(_back());
      },
      child: VolumeKeys(
        player: widget.player,
        child: ListenableBuilder(
          listenable: Listenable.merge([model, widget.link]),
          builder: (context, _) {
            final link = widget.link;
            if (!model.loaded || link.state == null) return const Scaffold();
            if (model.libraryEmpty && !link.paired && !model.showsTestLibrary) {
              return const FirstStart();
            }
            return _tabs(context);
          },
        ),
      ),
    ),
  );

  Widget _tabs(BuildContext context) => Scaffold(
    body: _TabFade(
      tab: _app.tab.value,
      child: IndexedStack(
        index: _app.tab.value.index,
        children: [
          for (final tab in PhoneTab.values)
            if (!_seen.contains(tab))
              const SizedBox.shrink()
            else
              Navigator(
                key: _app.navigators[tab],
                onGenerateRoute: (_) => MaterialPageRoute<void>(
                  builder: (_) => switch (tab) {
                    PhoneTab.home => const HomeTab(),
                    PhoneTab.library => LibraryTab(controller: _scroll),
                    PhoneTab.folders => const FoldersTab(),
                    PhoneTab.playlists => const PlaylistsTab(),
                  },
                ),
              ),
        ],
      ),
    ),
    bottomNavigationBar: SafeArea(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          _StatusLine(model: model),
          ListenableBuilder(
            listenable: _app.selection,
            builder: (context, _) => _app.selection.active
                ? _selectionBar()
                : Column(
                    children: [
                      PlayerBar(player: widget.player, onOpen: _app.openPlayer),
                      _TabBar(app: _app),
                    ],
                  ),
          ),
        ],
      ),
    ),
  );

  Widget _selectionBar() {
    final (app, link) = (_app, widget.link);
    return SelectionBar(
      selection: app.selection,
      onQueue: () => _withSelection((tracks) => app.addToQueue(tracks, next: false)),
      onAdd: app.addSelection,
      onRate: (stars) => _withSelection((tracks) => app.rate(tracks, stars)),
      onEdit: () => _withSelection(app.editTagsOf),
      onRemove: app.selection.inPlaylist && model.arrangeable
          ? () async {
              await removeFromPlaylist(context, model, app.selection.keys);
              app.selection.end();
            }
          : null,
      // Both leave out the songs that are there already.
      onCopy: link.paired
          ? () =>
                _withSelection((tracks) => orShowError(context, () => link.copyToComputer(tracks)))
          : null,
      onDownload: link.paired ? () => _withSelection(app.download) : null,
    );
  }

  Future<void> _scrollTest() async {
    Navigator.popUntil(context, (route) => route.isFirst);
    _app.showTab(PhoneTab.library);
    _app.navigators[PhoneTab.library]!.currentState?.popUntil((route) => route.isFirst);
    model.show(LibraryView.songs);
    await model.showTestLibrary();
    // The list must be on screen before it can scroll.
    await WidgetsBinding.instance.endOfFrame;
    if (!mounted || !_scroll.hasClients) return;
    final refreshRate = View.of(context).display.refreshRate;
    final result = await runScrollTest(_scroll, refreshRate);
    if (!mounted) return;
    await showDialog<void>(
      context: context,
      builder: (context) => AlertDialog(
        title: Text(result.passed ? 'Scrolling is smooth' : 'Scrolling is not smooth enough'),
        content: Text(
          'Missed frames: ${result.missed} of ${result.frames + result.missed} '
          '(${result.missedPercent.toStringAsFixed(2)}%, target under 1%)\n'
          'Longest gap: ${result.slowestMs.toStringAsFixed(1)} ms\n'
          'Screen: ${result.refreshRate.toStringAsFixed(0)} Hz',
        ),
        actions: [TextButton(onPressed: () => Navigator.pop(context), child: const Text('Close'))],
      ),
    );
  }
}

/// Fades to another tab.
class _TabFade extends StatefulWidget {
  const _TabFade({required this.tab, required this.child});

  final PhoneTab tab;
  final Widget child;

  @override
  State<_TabFade> createState() => _TabFadeState();
}

class _TabFadeState extends State<_TabFade> with SingleTickerProviderStateMixin {
  late final _motion = AnimationController(vsync: this, duration: Motion.medium, value: 1);
  late final _shown = CurvedAnimation(parent: _motion, curve: Motion.standard);

  @override
  void didUpdateWidget(_TabFade old) {
    super.didUpdateWidget(old);
    if (old.tab != widget.tab) _motion.forward(from: 0);
  }

  @override
  void dispose() {
    _shown.dispose();
    _motion.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => FadeTransition(
    opacity: _shown,
    child: ScaleTransition(
      scale: Tween(begin: 0.985, end: 1.0).animate(_shown),
      child: widget.child,
    ),
  );
}

class _TabBar extends StatelessWidget {
  const _TabBar({required this.app});

  final PhoneApp app;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(12, 8, 12, 10),
    child: Stack(
      children: [
        // Slides to the tab that is shown.
        Positioned.fill(
          child: AnimatedAlign(
            duration: Motion.medium,
            curve: Motion.standard,
            alignment: Alignment(app.tab.value.index * 2 / (PhoneTab.values.length - 1) - 1, 0),
            child: FractionallySizedBox(
              widthFactor: 1 / PhoneTab.values.length,
              child: DecoratedBox(
                decoration: BoxDecoration(
                  color: context.chosen,
                  borderRadius: BorderRadius.circular(14),
                ),
                child: const SizedBox.expand(),
              ),
            ),
          ),
        ),
        Row(
          children: [
            for (final tab in PhoneTab.values)
              Expanded(child: _tab(context, tab, chosen: tab == app.tab.value)),
          ],
        ),
      ],
    ),
  );

  Widget _tab(BuildContext context, PhoneTab tab, {required bool chosen}) {
    final color = chosen ? context.onChosen : context.colors.onSurfaceVariant;
    return Semantics(
      selected: chosen,
      button: true,
      child: Material(
        type: MaterialType.transparency,
        child: InkWell(
          borderRadius: BorderRadius.circular(14),
          onTap: () => app.showTab(tab),
          child: ColorFade(
            color: color,
            builder: (_, color, _) => SizedBox(
              height: 56,
              child: Column(
                mainAxisAlignment: MainAxisAlignment.center,
                spacing: 4,
                children: [
                  Icon(tab.icon, size: 22, color: color),
                  Text(
                    tab.label,
                    maxLines: 1,
                    style: TextStyle(
                      fontSize: 13,
                      height: 1.15,
                      fontWeight: chosen ? FontWeight.w700 : FontWeight.w500,
                      color: color,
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

/// What the scan does, or why it did not work.
class _StatusLine extends StatelessWidget {
  const _StatusLine({required this.model});

  final LibraryModel model;

  @override
  Widget build(BuildContext context) {
    final text = model.status ?? model.message;
    return AnimatedSize(
      duration: Motion.medium,
      curve: Motion.standard,
      alignment: Alignment.topCenter,
      child: text == null ? const SizedBox(width: double.infinity) : _line(context, text),
    );
  }

  Widget _line(BuildContext context, String text) {
    return Container(
      margin: const EdgeInsets.fromLTRB(10, 0, 10, 8),
      clipBehavior: Clip.antiAlias,
      decoration: BoxDecoration(color: context.notice, borderRadius: BorderRadius.circular(14)),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Row(
            children: [
              Expanded(
                child: Padding(
                  padding: const EdgeInsets.fromLTRB(16, 12, 16, 12),
                  child: Text(
                    text,
                    maxLines: 4,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(fontSize: 14),
                  ),
                ),
              ),
              if (!model.busy)
                IconButton(
                  tooltip: 'Close',
                  icon: const Icon(Icons.close, size: 20),
                  onPressed: model.clearMessage,
                ),
            ],
          ),
          if (model.busy) const LinearProgressIndicator(minHeight: 3),
        ],
      ),
    );
  }
}
