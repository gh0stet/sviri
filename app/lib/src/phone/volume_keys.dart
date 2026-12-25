import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../computer_controls.dart';
import '../phone_player.dart';
import '../theme.dart';
import 'phone_theme.dart';

/// While the computer plays, the volume keys change its volume, and a bar shows that. Android only
/// sends the keys here while the app is on screen. Anywhere else they are for this phone.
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

  /// The release of a key belongs to where its press went.
  final _held = <PhysicalKeyboardKey>{};

  @override
  void initState() {
    super.initState();
    HardwareKeyboard.instance.addHandler(_onKey);
  }

  @override
  void dispose() {
    HardwareKeyboard.instance.removeHandler(_onKey);
    _hide();
    super.dispose();
  }

  bool _onKey(KeyEvent event) {
    if (event is KeyUpEvent) return _held.remove(event.physicalKey);
    final by = switch (event.logicalKey) {
      LogicalKeyboardKey.audioVolumeUp => _step,
      LogicalKeyboardKey.audioVolumeDown => -_step,
      _ => null,
    };
    if (by == null || widget.player.computer == null) return false;
    _held.add(event.physicalKey);
    final volume = ((_wanted ?? widget.player.volume) + by).clamp(0, 100).toDouble();
    _wanted = volume;
    unawaited(widget.player.setVolume(volume));
    _show();
    return true;
  }

  void _show() {
    if (_bar == null) {
      _bar = OverlayEntry(builder: _build);
      // On top of every page.
      Overlay.of(context, rootOverlay: true).insert(_bar!);
    }
    _timer?.cancel();
    _timer = Timer(_shownFor, _hide);
  }

  void _hide() {
    _wanted = null;
    _timer?.cancel();
    _bar?.remove();
    _bar?.dispose();
    _bar = null;
  }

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
      child: ListenableBuilder(listenable: widget.player, builder: (context, _) => _content()),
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
