import '../motion.dart';

import 'package:material_ui/material_ui.dart';

import 'phone_app.dart';
import 'phone_theme.dart';

/// The top of a tab: its name, and what every tab has.
class TabHeader extends StatelessWidget {
  const TabHeader({super.key, required this.title, this.keys});

  final String title;

  /// The songs that "Select all" picks. Null where songs cannot be picked.
  final List<int> Function()? keys;

  @override
  Widget build(BuildContext context) {
    final app = PhoneApp.of(context);
    return SelectionHeader(
      keys: keys,
      child: Padding(
        padding: const EdgeInsets.only(left: 20, right: 8),
        child: SizedBox(
          height: 60,
          child: Row(
            children: [
              Expanded(child: PageTitle(title)),
              const _SearchButton(),
              IconButton(
                tooltip: 'Settings',
                icon: const Icon(Icons.settings_outlined),
                onPressed: () => app.openSettings(),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _SearchButton extends StatelessWidget {
  const _SearchButton();

  @override
  Widget build(BuildContext context) => IconButton(
    tooltip: 'Search',
    icon: const Icon(Icons.search),
    onPressed: () => PhoneApp.of(context).openSearch(),
  );
}

class PageTitle extends StatelessWidget {
  const PageTitle(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) => Semantics(
    header: true,
    child: Text(
      text,
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
      style: const TextStyle(fontSize: 32, fontWeight: FontWeight.w800, letterSpacing: -0.6),
    ),
  );
}

/// The top of a page that was opened from another one.
class BackHeader extends StatelessWidget {
  const BackHeader({
    super.key,
    required this.label,
    this.onBack,
    this.actions = const [],
    this.keys,
  });

  /// Where it leads.
  final String label;
  final VoidCallback? onBack;
  final List<Widget> actions;
  final List<int> Function()? keys;

  @override
  Widget build(BuildContext context) => SelectionHeader(
    keys: keys,
    child: SizedBox(
      height: 52,
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 8),
        child: Row(
          children: [
            Expanded(
              child: Align(
                alignment: Alignment.centerLeft,
                child: TextButton.icon(
                  onPressed: onBack ?? () => Navigator.maybePop(context),
                  icon: const Icon(Icons.arrow_back_ios_new, size: 20),
                  label: Text(label, maxLines: 1, overflow: TextOverflow.ellipsis),
                  style: TextButton.styleFrom(
                    textStyle: const TextStyle(
                      fontFamily: 'Onest',
                      fontSize: 16,
                      fontWeight: FontWeight.w500,
                    ),
                  ),
                ),
              ),
            ),
            ...actions,
          ],
        ),
      ),
    ),
  );
}

/// Takes the place of a page's top while songs are being picked.
class SelectionHeader extends StatelessWidget {
  const SelectionHeader({super.key, required this.child, this.keys});

  final Widget child;
  final List<int> Function()? keys;

  @override
  Widget build(BuildContext context) {
    final app = PhoneApp.of(context);
    final selection = app.selection;
    return ListenableBuilder(
      listenable: selection,
      child: child,
      builder: (context, child) {
        if (!selection.active) return child!;
        final target = selection.target;
        final text = target == null
            ? '${selection.length} selected'
            : selection.length == 0
            ? 'Tap songs for ${target.name}'
            : '${selection.length} for ${target.name}';
        return SizedBox(
          height: 60,
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 8),
            child: Row(
              children: [
                IconButton(
                  tooltip: 'Cancel',
                  icon: const Icon(Icons.close),
                  onPressed: app.endSelection,
                ),
                const SizedBox(width: 4),
                Expanded(
                  child: Text(
                    text,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: const TextStyle(fontSize: 21, fontWeight: FontWeight.w700),
                  ),
                ),
                if (!selection.inPlaylist) const _SearchButton(),
                if (keys case final keys?)
                  TextButton(
                    onPressed: () => selection.addAll(keys()),
                    child: const Text('Select all'),
                  ),
              ],
            ),
          ),
        );
      },
    );
  }
}

/// The name of a part of a page.
class SectionTitle extends StatelessWidget {
  const SectionTitle(this.text, {super.key, this.onViewAll});

  final String text;
  final VoidCallback? onViewAll;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(20, 10, 10, 2),
    child: ConstrainedBox(
      constraints: const BoxConstraints(minHeight: 48),
      child: Row(
        children: [
          Expanded(
            child: Semantics(
              header: true,
              child: Text(
                text,
                style: const TextStyle(
                  fontSize: 21,
                  fontWeight: FontWeight.w700,
                  letterSpacing: -0.2,
                ),
              ),
            ),
          ),
          if (onViewAll != null) TextButton(onPressed: onViewAll, child: const Text('View all')),
        ],
      ),
    ),
  );
}

/// One of several, in a row that can be scrolled.
class Choices<T> extends StatelessWidget {
  const Choices({super.key, required this.value, required this.choices, required this.onChanged});

  final T value;
  final Map<T, String> choices;
  final ValueChanged<T> onChanged;

  @override
  Widget build(BuildContext context) => SizedBox(
    height: 54,
    child: ListView(
      scrollDirection: Axis.horizontal,
      padding: const EdgeInsets.fromLTRB(20, 0, 20, 10),
      children: [
        for (final MapEntry(:key, value: name) in choices.entries)
          Padding(
            padding: const EdgeInsets.only(right: 8),
            child: Semantics(
              selected: key == value,
              button: true,
              child: ColorFade(
                color: key == value ? context.chosen : context.choice,
                builder: (_, color, child) => Material(
                  color: color,
                  borderRadius: BorderRadius.circular(12),
                  clipBehavior: Clip.antiAlias,
                  child: child,
                ),
                child: InkWell(
                  onTap: () => onChanged(key),
                  child: Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 17),
                    child: Center(
                      child: Text(
                        name,
                        style: TextStyle(
                          fontSize: 15,
                          fontWeight: FontWeight.w600,
                          color: key == value ? context.onChosen : context.colors.onSurface,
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

/// A large button. The quiet one stands next to a more important one.
class LargeButton extends StatelessWidget {
  const LargeButton({
    super.key,
    required this.label,
    required this.onPressed,
    this.icon,
    this.quiet = false,
    this.height = 52,
  });

  final String label;
  final IconData? icon;
  final VoidCallback? onPressed;
  final bool quiet;
  final double height;

  @override
  Widget build(BuildContext context) => PressScale(
    child: FilledButton(
      onPressed: onPressed,
      style: FilledButton.styleFrom(
        minimumSize: Size(48, height),
        padding: const EdgeInsets.symmetric(horizontal: 14),
        backgroundColor: quiet ? context.quietButton : null,
        foregroundColor: quiet ? context.colors.primary : null,
        textStyle: const TextStyle(fontFamily: 'Onest', fontSize: 16, fontWeight: FontWeight.w600),
      ),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        mainAxisAlignment: MainAxisAlignment.center,
        spacing: 9,
        children: [
          if (icon != null) Icon(icon, size: 21),
          Flexible(child: Text(label, maxLines: 1, overflow: TextOverflow.ellipsis)),
        ],
      ),
    ),
  );
}

/// Plays a list from its start or in random order, and downloads it.
class PlayButtons extends StatelessWidget {
  const PlayButtons({
    super.key,
    required this.onPlay,
    required this.onShuffle,
    required this.onDownload,
  });

  final VoidCallback? onPlay;
  final VoidCallback? onShuffle;

  /// Null leaves it out: there is nothing that is only on the computer.
  final VoidCallback? onDownload;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(20, 0, 20, 16),
    child: Row(
      spacing: 10,
      children: [
        Expanded(
          child: LargeButton(label: 'Play', icon: Icons.play_arrow_rounded, onPressed: onPlay),
        ),
        Expanded(
          child: LargeButton(
            label: 'Shuffle',
            icon: Icons.shuffle_rounded,
            quiet: true,
            onPressed: onShuffle,
          ),
        ),
        if (onDownload != null)
          Tooltip(
            message: 'Download all to this phone',
            child: SizedBox(
              width: 52,
              height: 52,
              child: Material(
                color: context.quietButton,
                borderRadius: BorderRadius.circular(14),
                clipBehavior: Clip.antiAlias,
                child: InkWell(
                  onTap: onDownload,
                  child: Icon(
                    Icons.download_rounded,
                    color: context.colors.primary,
                    semanticLabel: 'Download all to this phone',
                  ),
                ),
              ),
            ),
          ),
      ],
    ),
  );
}

/// A line with an icon or a picture, a name and what it is.
class ItemTile extends StatelessWidget {
  const ItemTile({
    super.key,
    required this.leading,
    required this.title,
    required this.onTap,
    this.subtitle,
    this.trailing,
    this.height = 64,
  });

  final Widget leading;
  final String title;
  final String? subtitle;
  final Widget? trailing;
  final VoidCallback onTap;
  final double height;

  @override
  Widget build(BuildContext context) => InkWell(
    onTap: onTap,
    child: Container(
      height: height,
      padding: const EdgeInsets.only(left: 20, right: 6),
      decoration: BoxDecoration(
        border: Border(bottom: BorderSide(color: context.colors.outlineVariant)),
      ),
      child: Row(
        children: [
          leading,
          const SizedBox(width: 14),
          Expanded(
            child: Column(
              mainAxisAlignment: MainAxisAlignment.center,
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  title,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(fontSize: 16, fontWeight: FontWeight.w500),
                ),
                if (subtitle case final subtitle?)
                  Text(
                    subtitle,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(fontSize: 13.5, color: context.colors.onSurfaceVariant),
                  ),
              ],
            ),
          ),
          trailing ??
              Padding(
                padding: const EdgeInsets.all(12),
                child: Icon(Icons.chevron_right, color: context.colors.onSurfaceVariant),
              ),
        ],
      ),
    ),
  );
}

/// An icon in the size and shape of a small cover.
class IconCover extends StatelessWidget {
  const IconCover(this.icon, {super.key, this.size = 44});

  final IconData icon;
  final double size;

  @override
  Widget build(BuildContext context) => Container(
    width: size,
    height: size,
    decoration: BoxDecoration(
      color: context.quietButton,
      borderRadius: BorderRadius.circular(size / 5.5),
    ),
    child: Icon(icon, size: size / 2, color: context.colors.primary),
  );
}
