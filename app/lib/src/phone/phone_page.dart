import 'package:material_ui/material_ui.dart';

import '../motion.dart';
import '../settings/settings_page.dart';
import 'parts.dart';
import 'phone_theme.dart';

/// A page over the tabs with groups of settings.
class PhonePage extends StatelessWidget {
  const PhonePage({super.key, required this.title, required this.children, this.bottom});

  final String title;
  final List<Widget> children;

  /// Stays at the bottom of the screen.
  final Widget? bottom;

  @override
  Widget build(BuildContext context) => SettingsCards(
    child: Scaffold(
      body: SafeArea(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            const BackHeader(label: 'Back'),
            Expanded(
              child: SingleChildScrollView(
                padding: const EdgeInsets.only(bottom: 32),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Padding(
                      padding: const EdgeInsets.fromLTRB(20, 4, 20, 4),
                      child: PageTitle(title),
                    ),
                    ...children,
                  ],
                ),
              ),
            ),
            ?bottom,
          ],
        ),
      ),
    ),
  );
}

/// Several choices next to each other, for few and short ones.
class SegmentedChoice<T> extends StatelessWidget {
  const SegmentedChoice({
    super.key,
    required this.value,
    required this.choices,
    required this.onChanged,
  });

  final T value;
  final Map<T, String> choices;
  final ValueChanged<T> onChanged;

  @override
  Widget build(BuildContext context) => Container(
    padding: const EdgeInsets.all(4),
    decoration: BoxDecoration(
      color: context.colors.surface,
      borderRadius: BorderRadius.circular(14),
    ),
    child: Row(
      children: [
        for (final MapEntry(:key, value: name) in choices.entries)
          Expanded(
            child: Semantics(
              selected: key == value,
              button: true,
              child: ColorFade(
                color: key == value ? context.chosen : context.chosen.withValues(alpha: 0),
                builder: (_, color, child) => Material(
                  color: color,
                  borderRadius: BorderRadius.circular(11),
                  clipBehavior: Clip.antiAlias,
                  child: child,
                ),
                child: InkWell(
                  onTap: () => onChanged(key),
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(minHeight: 44),
                    child: Center(
                      child: Text(
                        name,
                        style: TextStyle(
                          fontSize: 15,
                          fontWeight: FontWeight.w600,
                          color: key == value ? context.onChosen : context.colors.onSurfaceVariant,
                        ),
                      ),
                    ),
                  ),
                ),
              ),
            ),
          ),
      ],
    ),
  );
}
