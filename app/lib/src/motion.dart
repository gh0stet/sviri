import 'dart:async';

import 'package:flutter/widgets.dart';

/// How everything in the app moves. Short, and all alike: fast at first, then coming to rest.
///
/// If the user has asked the system for less motion, Flutter shortens all of these to almost nothing.
abstract final class Motion {
  /// Something that answers a finger, such as a button that is pressed.
  static const short = Duration(milliseconds: 140);

  /// Something that changes in its place, such as an icon, a colour or a tab.
  static const medium = Duration(milliseconds: 240);

  /// Something that moves across the screen, such as a page or a sheet.
  static const long = Duration(milliseconds: 420);

  static const standard = Curves.easeOutCubic;

  /// For long ways. Most of it is done in the first third.
  static const travel = Cubic(0.2, 0.9, 0.1, 1);

  /// For a sheet that comes from the bottom.
  static final sheet = AnimationStyle(
    curve: travel,
    reverseCurve: standard.flipped,
    duration: long,
    reverseDuration: medium,
  );
}

/// Gets a little smaller while a finger is on it.
class PressScale extends StatefulWidget {
  const PressScale({super.key, required this.child, this.scale = 0.96});

  final Widget child;
  final double scale;

  @override
  State<PressScale> createState() => _PressScaleState();
}

class _PressScaleState extends State<PressScale> {
  /// A finger that moves on right away scrolls.
  static const _wait = Duration(milliseconds: 50);

  Timer? _timer;
  bool _pressed = false;

  void _down(PointerDownEvent event) {
    _timer?.cancel();
    _timer = Timer(_wait, () => setState(() => _pressed = true));
  }

  void _move(PointerMoveEvent event) {
    if (event.localDelta.distance > 3) _up();
  }

  void _up() {
    _timer?.cancel();
    if (_pressed) setState(() => _pressed = false);
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Listener(
    onPointerDown: _down,
    onPointerMove: _move,
    onPointerUp: (_) => _up(),
    onPointerCancel: (_) => _up(),
    child: AnimatedScale(
      scale: _pressed ? widget.scale : 1,
      duration: _pressed ? Motion.short : Motion.medium,
      curve: Motion.standard,
      child: widget.child,
    ),
  );
}

/// Fades to a new [child] when that has another key or type.
class Swap extends StatelessWidget {
  const Swap({
    super.key,
    required this.child,
    this.alignment = Alignment.center,
    this.grow = false,
  });

  final Widget child;
  final Alignment alignment;

  /// The new one also grows to its size, for icons.
  final bool grow;

  @override
  Widget build(BuildContext context) => AnimatedSwitcher(
    duration: Motion.medium,
    switchInCurve: Motion.standard,
    switchOutCurve: Motion.standard.flipped,
    layoutBuilder: (current, previous) =>
        Stack(alignment: alignment, children: [...previous, ?current]),
    transitionBuilder: (child, animation) => FadeTransition(
      opacity: animation,
      child: grow
          ? ScaleTransition(scale: Tween(begin: 0.6, end: 1.0).animate(animation), child: child)
          : child,
    ),
    child: child,
  );
}

/// Fades in when it is first shown.
class FadeIn extends StatelessWidget {
  const FadeIn({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) => TweenAnimationBuilder(
    tween: Tween(begin: 0.0, end: 1.0),
    duration: Motion.medium,
    curve: Motion.standard,
    builder: (_, opacity, child) => Opacity(opacity: opacity, child: child),
    child: child,
  );
}

/// Changes from one colour to the next without a jump.
class ColorFade extends StatelessWidget {
  const ColorFade({super.key, required this.color, required this.builder, this.child});

  final Color color;
  final Widget Function(BuildContext context, Color color, Widget? child) builder;
  final Widget? child;

  @override
  Widget build(BuildContext context) => TweenAnimationBuilder<Color?>(
    tween: ColorTween(end: color),
    duration: Motion.medium,
    curve: Motion.standard,
    builder: (context, color, child) => builder(context, color!, child),
    child: child,
  );
}
