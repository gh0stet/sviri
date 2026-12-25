import 'package:material_ui/material_ui.dart';

import '../phone/phone_page.dart';
import '../settings.dart';
import 'settings_page.dart';

const themeSetting = Setting('theme', ThemeMode.dark, ThemeMode.values);

class AppearanceGroup extends StatelessWidget {
  const AppearanceGroup({super.key, required this.settings});

  final Settings settings;

  @override
  Widget build(BuildContext context) => SettingsGroup(
    title: 'Appearance',
    children: [
      ListenableBuilder(
        listenable: settings,
        builder: (context, _) => SettingsCards.of(context)
            ? _segments(context)
            : ChoiceTile(
                title: 'Theme',
                value: settings.get(themeSetting),
                choices: const {
                  ThemeMode.dark: 'Black',
                  ThemeMode.light: 'Light',
                  ThemeMode.system: 'Same as the system',
                },
                onChanged: (theme) => settings.set(themeSetting, theme),
              ),
      ),
    ],
  );

  Widget _segments(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(14, 14, 14, 14),
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: 10,
      children: [
        const Padding(
          padding: EdgeInsets.only(left: 4),
          child: Text('Theme', style: TextStyle(fontSize: 16, fontWeight: FontWeight.w500)),
        ),
        SegmentedChoice(
          value: settings.get(themeSetting),
          choices: const {
            ThemeMode.dark: 'Black',
            ThemeMode.light: 'Light',
            ThemeMode.system: 'System',
          },
          onChanged: (theme) => settings.set(themeSetting, theme),
        ),
      ],
    ),
  );
}
