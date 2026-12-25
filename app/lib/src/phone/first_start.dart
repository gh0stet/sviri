import 'package:material_ui/material_ui.dart';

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
    final model = app.model;
    final text = model.status ?? model.message;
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
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  mainAxisSize: MainAxisSize.min,
                  spacing: 12,
                  children: [
                    if (text != null) Text(text, style: const TextStyle(fontSize: 15)),
                    if (model.busy) const LinearProgressIndicator(),
                    LargeButton(
                      label: 'Connect my computer',
                      icon: Icons.laptop_rounded,
                      onPressed: app.openSync,
                    ),
                    LargeButton(
                      label: 'Find music on this phone',
                      icon: Icons.smartphone_rounded,
                      quiet: true,
                      onPressed: model.busy ? null : model.scanPhone,
                    ),
                    Text(
                      'No account. Both devices talk over your own Wi-Fi.',
                      style: TextStyle(fontSize: 14, color: context.colors.onSurfaceVariant),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ],
      ),
    );
  }
}
