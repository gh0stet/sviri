import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../feedback.dart';
import '../rust/api/sync.dart' show ComputerLink;
import 'phone_app.dart';
import 'phone_theme.dart';

/// Says that the computer is out of reach, and what can be played anyway.
class OfflineBanner extends StatefulWidget {
  const OfflineBanner({super.key});

  @override
  State<OfflineBanner> createState() => _OfflineBannerState();
}

class _OfflineBannerState extends State<OfflineBanner> {
  /// Finding the computer takes a moment after the app was opened.
  static const _patience = Duration(seconds: 6);

  late final PhoneApp app = PhoneApp.of(context);
  Timer? _timer;
  bool _lost = false;
  int? _here;

  @override
  void initState() {
    super.initState();
    app.player.addListener(_onPlayer);
    app.link.addListener(_onPlayer);
    _onPlayer();
  }

  @override
  void dispose() {
    app.player.removeListener(_onPlayer);
    app.link.removeListener(_onPlayer);
    _timer?.cancel();
    super.dispose();
  }

  void _onPlayer() {
    final away = app.link.paired && app.player.computerLink == ComputerLink.searching;
    if (!away) {
      _timer?.cancel();
      _timer = null;
      if (_lost) setState(() => _lost = false);
      return;
    }
    _timer ??= Timer(_patience, () async {
      final library = app.library;
      final ids = await library.trackIds(order: app.model.order);
      final here = await library.playableOffline(ids: ids);
      if (!mounted || _timer == null) return;
      setState(() {
        _here = here.length;
        _lost = true;
      });
    });
  }

  @override
  Widget build(BuildContext context) {
    if (!_lost) return const SizedBox.shrink();
    final name = app.player.computerName;
    return Container(
      margin: const EdgeInsets.fromLTRB(16, 0, 16, 12),
      padding: const EdgeInsets.fromLTRB(18, 10, 8, 10),
      decoration: BoxDecoration(color: context.notice, borderRadius: BorderRadius.circular(16)),
      child: Row(
        children: [
          Icon(Icons.link_off, size: 22, color: context.colors.primary),
          const SizedBox(width: 14),
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              spacing: 2,
              children: [
                Text(
                  '${name[0].toUpperCase()}${name.substring(1)} is out of reach',
                  style: const TextStyle(fontSize: 15, fontWeight: FontWeight.w600),
                ),
                Text(
                  _here == 0
                      ? 'No songs are on this phone.'
                      : 'You can play the ${countSongs(_here!)} on this phone.',
                  style: TextStyle(fontSize: 14, color: context.colors.onSurfaceVariant),
                ),
              ],
            ),
          ),
          TextButton(onPressed: app.link.syncNow, child: const Text('Try again')),
        ],
      ),
    );
  }
}
