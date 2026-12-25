import 'package:material_ui/material_ui.dart';

import '../library_model.dart';
import '../motion.dart';
import '../platform.dart';
import '../theme.dart';
import 'parts.dart';
import 'phone_app.dart';
import 'phone_theme.dart';

/// What the app shows until there is a song, on this phone or on a computer.
class FirstStart extends StatelessWidget {
  const FirstStart({super.key});

  @override
  Widget build(BuildContext context) {
    final app = PhoneApp.of(context);
    return Scaffold(
      backgroundColor: SviriColors.deep,
      body: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Expanded(
            child: SafeArea(
              bottom: false,
              child: SingleChildScrollView(
                padding: const EdgeInsets.fromLTRB(28, 72, 28, 24),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Image.asset('assets/logo_large.png', height: 68, semanticLabel: 'Sviri'),
                    const SizedBox(height: 44),
                    const Text(
                      'Your music,\non both devices.',
                      style: TextStyle(
                        fontSize: 38,
                        height: 1.18,
                        fontWeight: FontWeight.w800,
                        letterSpacing: -0.8,
                        color: onBurgundy,
                      ),
                    ),
                    const SizedBox(height: 16),
                    const Text(
                      'Connect your computer and this phone becomes its remote. Or just play '
                      'what is on the phone.',
                      style: TextStyle(fontSize: 17, height: 1.5, color: onBurgundyMuted),
                    ),
                  ],
                ),
              ),
            ),
          ),
          Material(
            color: context.playerPanel,
            borderRadius: const BorderRadius.vertical(top: Radius.circular(28)),
            child: SafeArea(
              top: false,
              child: Padding(
                padding: const EdgeInsets.fromLTRB(20, 24, 20, 16),
                // This page is made once, so it has to look at the library itself.
                child: ListenableBuilder(
                  listenable: app.model,
                  builder: (context, _) => _actions(context, app),
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _actions(BuildContext context, PhoneApp app) {
    final model = app.model;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      mainAxisSize: MainAxisSize.min,
      spacing: 12,
      children: [
        AnimatedSize(
          duration: context.motion(Motion.medium),
          curve: Motion.standard,
          alignment: Alignment.bottomCenter,
          child: _Result(model: model),
        ),
        LargeButton(
          label: 'Connect my computer',
          icon: Icons.laptop_rounded,
          onPressed: app.openSync,
        ),
        LargeButton(
          label: model.busy
              ? 'Looking for music'
              : model.phoneScan == null
              ? 'Find music on this phone'
              : 'Look again on this phone',
          icon: Icons.smartphone_rounded,
          quiet: true,
          onPressed: model.busy ? null : app.findMusic,
        ),
        Text(
          'No account. Both devices talk over your own Wi-Fi.',
          style: TextStyle(fontSize: 14, color: context.colors.onSurfaceVariant),
        ),
      ],
    );
  }
}

/// What the search for songs on this phone does, or why it found none.
class _Result extends StatelessWidget {
  const _Result({required this.model});

  final LibraryModel model;

  @override
  Widget build(BuildContext context) {
    if (model.status case final status?) {
      return Semantics(
        liveRegion: true,
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          spacing: 12,
          children: [
            Text(status, style: const TextStyle(fontSize: 15)),
            const LinearProgressIndicator(),
          ],
        ),
      );
    }
    final (title, text) = switch (model.phoneScan) {
      null => (null, model.message),
      PhoneScan.empty => (
        'No songs on this phone',
        'Sviri looked in the memory of the phone and on its memory card. It leaves out ringtones '
            'and recordings.\n\n'
            'Connect your computer to play or download the songs from there. Or copy songs into '
            'the Music folder of this phone, and look again.',
      ),
      PhoneScan.refused => (
        'Sviri may not see your songs',
        'Allow "Music and audio" for Sviri in the Android settings, and look again.',
      ),
      PhoneScan.failed => ('Looking for music did not work', model.message),
    };
    if (text == null) return const SizedBox(width: double.infinity);
    return Semantics(
      liveRegion: true,
      child: Container(
        width: double.infinity,
        padding: const EdgeInsets.fromLTRB(16, 14, 16, 14),
        decoration: BoxDecoration(color: context.notice, borderRadius: BorderRadius.circular(16)),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          spacing: 6,
          children: [
            if (title != null)
              Text(title, style: const TextStyle(fontSize: 17, fontWeight: FontWeight.w700)),
            Text(text, style: const TextStyle(fontSize: 15, height: 1.45)),
            if (model.phoneScan == PhoneScan.refused)
              TextButton(
                style: TextButton.styleFrom(padding: EdgeInsets.zero),
                onPressed: Platform.openAppSettings,
                child: const Text('Open the Android settings'),
              ),
          ],
        ),
      ),
    );
  }
}
