import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../computer_controls.dart';
import '../motion.dart';
import '../phone_player.dart';
import '../platform.dart';
import '../theme.dart';
import 'phone_theme.dart';

/// While the computer plays, the volume keys change its volume, and a bar shows that. The Android
/// activity only sends them while it is on screen. Anywhere else they are for this phone.
class VolumeKeys extends StatefulWidget {
  const VolumeKeys({super.key, required this.player, required this.child});

  final PhonePlayer player;
  final Widget child;

  @override
  State<VolumeKeys> createState() => _VolumeKeysState();
}

class _VolumeKeysState extends State<VolumeKeys> {
  static const _step = 5.0;
  static const _shownFor = Duration(seconds: 2);

  OverlayEntry? _bar;
  Timer? _timer;

  /// What the last press asked for. The player says so only a moment later, and a held key is faster.
  double? _wanted;

  @override
  void initState() {
    super.initState();
    Platform.channel.setMethodCallHandler(_onCall);
  }

  @override
  void dispose() {
    Platform.channel.setMethodCallHandler(null);
    _timer?.cancel();
    _remove();
    _shown.dispose();
    super.dispose();
  }

  Future<void> _onCall(MethodCall call) async {
    if (call.method != 'volumeKey' || widget.player.computer == null) return;
    final by = (call.arguments as int) * _step;
    final volume = ((_wanted ?? widget.player.volume) + by).clamp(0, 100).toDouble();
    _wanted = volume;
    unawaited(widget.player.setVolume(volume));
    _show();
  }

  void _show() {
    if (_bar == null) {
      _bar = OverlayEntry(builder: _build);
      // On top of every page.
      Overlay.of(context, rootOverlay: true).insert(_bar!);
    }
    _shown.value = true;
    _timer?.cancel();
    _timer = Timer(_shownFor, _hide);
  }

  void _hide() {
    _wanted = null;
    _timer?.cancel();
    _shown.value = false;
  }

  /// After it has faded out.
  void _remove() {
    _bar?.remove();
    _bar?.dispose();
    _bar = null;
  }

  final _shown = ValueNotifier(false);

  @override
  Widget build(BuildContext context) => widget.child;

  Widget _build(BuildContext context) => Positioned(
    top: MediaQuery.viewPaddingOf(context).top + 8,
    left: 16,
    right: 16,
    // A finger on the slider keeps it there.
    child: Listener(
      onPointerDown: (_) {
        _timer?.cancel();
        _wanted = null;
      },
      onPointerUp: (_) => _show(),
      onPointerCancel: (_) => _show(),
      child: ValueListenableBuilder(
        valueListenable: _shown,
        child: ListenableBuilder(listenable: widget.player, builder: (context, _) => _content()),
        builder: (context, shown, child) => TweenAnimationBuilder(
          tween: Tween(begin: 0.0, end: shown ? 1.0 : 0.0),
          duration: Motion.medium,
          curve: Motion.standard,
          onEnd: () {
            if (!_shown.value) _remove();
          },
          builder: (_, part, child) => Opacity(
            opacity: part,
            child: Transform.translate(offset: Offset(0, -24 * (1 - part)), child: child),
          ),
          child: child,
        ),
      ),
    ),
  );

  Widget _content() => Material(
    color: SviriColors.deep,
    elevation: 8,
    borderRadius: BorderRadius.circular(18),
    child: Padding(
      padding: const EdgeInsets.fromLTRB(18, 12, 12, 4),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          Row(
            spacing: 10,
            children: [
              const Icon(Icons.laptop_rounded, size: 20, color: SviriColors.peach),
              Expanded(
                child: Text(
                  'Volume of ${widget.player.computerName}',
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(
                    fontSize: 15,
                    fontWeight: FontWeight.w700,
                    color: onBurgundy,
                  ),
                ),
              ),
            ],
          ),
          VolumeSlider(player: widget.player),
        ],
      ),
    ),
  );
}
