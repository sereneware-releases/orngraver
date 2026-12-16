# Orngraver geometry specification

This document describes the mathematical rules behind Orngraver's geometry
engine. It covers how guides are parameterized, how waves and fills are
constructed, how rhythm effects alter construction time, and how repeated
copies are transformed.

## Numeric constants

| Value | Use |
|---:|---|
| `2π` | full turn in radians |
| `1.0` | normalized endpoint / unity |
| `-1.0` | sign reversal and negative wave coefficient |
| `0.5` | midpoint and half-cycle calculations |
| `0.75` | three-quarter position |
| `0.25` | quarter turn |
| `100.0` | percent denominator |
| `0.01` | percent-to-fraction conversion |
| `1e-10` | floating-point equality tolerance |
| `0.9999999` | integer-boundary rounding guard |
| `1e-7` | integer-boundary rounding guard |
| `180.0` | degree conversion |
| `90.0` | principal-angle wrap boundary |
| `360.0` | full turn in degrees |

## Construction time

Construction time maps path parameter `t ∈ [0,1]` into a normalized cycle time:

```text
u = timeBeg/100 + t * timeDelta/100
```

Reversing a base changes this to `1-u`. Values within `1e-10` of `0` or `1`
snap to those endpoints. When a construction window lies outside `[0,1]`, the
value wraps into the unit interval for the normalized time helper, while
recursive star and polygon vertex evaluation can request times outside `[0,1]`;
open bases extrapolate rather than clamp in that case.

Default construction parameters are:

```text
timeBeg  = 0
timeDelta = 100
arc start = 0 degrees
arc delta = 360 degrees
reverse   = false
```

Normal construction therefore spans `u ∈ [0,1]`.

## Guide shapes

### Line

Let `Pstart`, `Pend`, `Pcenter`, `direction`, and `L` describe the line. Four
equivalent construction modes are available:

```text
start-to-end:
  P(u) = Pstart + u(Pend-Pstart)

start, length, direction:
  P(u) = Pstart + uL direction

end, length, direction:
  P(u) = Pend + (u-1)L direction

center, length, direction:
  P(u) = Pcenter + (u-1/2)L direction
```

Orngraver's center, length, and angle controls implement the center form. For a
reversed line, `u` becomes `1-u` and the first derivative changes sign; higher
derivatives are zero.

### Ellipse / circle

Arc degrees are geometric center angles, but ellipse construction uses the
eccentric anomaly. Fold the geometric angle into `[-90°,+90°]` while counting
half-turns `h`, then convert:

```text
thetaEcc = atan(tan(thetaGeom) * width/height) + h*pi
a0 = DeCirclize(arcStart)
a1 = DeCirclize(arcStart + arcDelta)
P(u) = ((width/2)  cos(2pi(a0+u(a1-a0))),
        (height/2) sin(2pi(a0+u(a1-a0))))
```

The end conversion is evaluated only when `arcDelta > 0`; for zero or negative
arc delta the span is exactly zero. Reversed ellipses mirror the parameter as
`2pi-theta`. These rules live in `ellipse_decirclize` and
`ellipse_arc_parameters`.

### Rectangle / square

Rectangle normalized time divides the cycle into center-angle-proportioned side
spans rather than four equal side lengths; within each side it interpolates
linearly in x or y. For width `w`, height `h`, half extents `x=w/2`, `y=h/2`:

```text
A = atan(w/h)/(2pi)
C = 1/4 - A
X = x/A
Y = y/C
```

For `q` modulo 1:

```text
0     <= q < C     : ( +x,  qY          )
C     <= q < 1/2-C : ( -(q-1/4)X, +y    )
1/2-C <= q < 1/2+C : ( -x, -(q-1/2)Y    )
1/2+C <= q < 1-C   : (  (q-3/4)X, -y    )
1-C   <= q < 1     : ( +x,  (q-1)Y      )
```

The inverse mapping converts geometric angles to this parameter. As with the
ellipse, a nonpositive arc delta produces a zero span. Exact two-sided tangent
selection at corners is approximated by polyline tangents.

### Spiral

```text
theta = 2pi * rotations * u
r     = startRadius + u(endRadius-startRadius)
P     = (r cos theta, r sin theta)
```

A reversed spiral negates local `y` before object rotation and translation.
Constructor defaults are start radius `0`, end radius `100`, and rotation count
`1`.

## Wave curves and raw coefficients

Before scaling, Orngraver's one-ancestor wave kinds produce these local pencil
coordinates with `theta = phaseRadians + 2pi * frequency * u`:

| Orngraver kind | raw `(x,y)` |
|---|---|
| smooth wave | `(0, sin theta)` |
| coils | `(cos theta, sin theta)` |
| figure eight | `(-sin 2theta, sin theta)` |
| saw | `(cos 2theta, sin theta)` |
| brace loops | `(cos 2theta, sin 3theta)` |
| petals | `(cos theta, triangular(theta))` |

The petal curve folds `theta/(2pi)-1/4` at integer boundaries. Away from
endpoint-side discontinuities this is the same continuous waveform as
`(2/pi) asin(sin theta)`, which Orngraver uses.

## Phase, frequency, symmetry, and frequency modulation

Wave angle is:

```text
theta = phaseRadians + 2pi * frequency * u
```

When frequency modulation is active:

```text
m     = fmFrequency * (2pi*u - fmPhaseRadians)
theta = phaseRadians + 2pi*frequency*u
        + (fmAmplitude/fmFrequency) * sin(m)
```

Relevant defaults are:

```text
phase:                0 degrees
frequency:            1
ratio:                0 percent
symmetry frequency:   0
symmetry phase:       0 degrees
FM enabled:           false
FM amplitude:         0
FM frequency:         0
FM phase:             0 degrees
```

Symmetry and frequency modulation apply only to the wave families: smooth
wave, coils, figure eight, saw, brace loops, and petals. They do not apply to
blend, polygon, zigzag star, notched steps, offset, or related polygon-based
forms. Frequency modulation is active when the FM enable flag is set and both
amplitude and frequency are nonzero. Symmetry is active when its enable flag is
set and its frequency is nonzero. The test is exact `!= 0.0`: negative
frequencies are active too and are not clamped or ignored. Orngraver treats
nonzero values as the enabled state for the kinds it represents.

Symmetry is alternating reverse playback. With symmetry frequency `S`, phase
`P`, segment length `L=2pi/S`:

```text
z = 2pi*u - P
n = floor(z/L)        (with a 1e-7 boundary guard)
r = z - nL
waveTime = (r + P)/(2pi)     when n is even
waveTime = (L-r + P)/(2pi)   when n is odd
```

Endpoint derivative-side selection uses `1e-10`; Orngraver reproduces the
position mapping but not the separate left/right derivative choice.

## Local wave scaling, rotation, and translation

One-ancestor wave coordinates `(x,y)` are transformed as:

```text
sx = x * sideScale
sy = y * heightScale
out.x = sx*cosA - sy*sinA + xTranslation
out.y = sx*sinA + sy*cosA + yTranslation
```

Defaults are side scale `0`, height scale `1`, translation `(0,0)`, and angle
`0°`. Orngraver's `side_size`, `amplitude`, `directional_angle`,
`directional_offset`, and `base_offset` implement those five roles in that
order.

In a two-ancestor fill, raw wave coordinates do **not** receive the height
scale, local rotation, or local translation; only the side coordinate is scaled
by side scale. The edge separation supplies the crosswise amplitude.

## Piecewise tooth, star, and polygon rules

For these kinds a zero frequency is replaced by `1`; a nonzero frequency is not
clamped to 1. The substitution is inside the curve evaluator, so it applies
both to one-ancestor motion curves and to two-ancestor notched/zigzag fill
curves.

Notched steps use:

```text
n = floor(2f * (u + phaseRadians/(2pi f)))
y = +1 for even n, -1 for odd n
```

with endpoint-side corrections at exact boundaries. Since
`theta=phase+2pi f u`, this is equivalently the parity of `floor(theta/pi)`
away from boundaries. Orngraver uses this rule for both motion and fill notch
curves rather than inferring the sign from `sin theta`.

Zigzag star uses:

```text
s = (phaseRadians + pi/2)/(2pi f)
vertex times u_n = n/(2f) - s
amplitude -1 for even n, +1 for odd n
```

and linearly interpolates final evaluated positions between adjacent vertices.
Thus segments are straight in final screen space.

Polygon chords use:

```text
s = phaseRadians/(2pi f)
vertex times u_n = n/f - s
```

and the same final-position interpolation. Both evaluators evaluate the parent
at the surrounding vertex times even when phase puts those times outside
`[0,1]`; Orngraver therefore extrapolates open parent frames instead of clamping
them.

## Two-ancestor fills and blend

Edge percentage offsets are applied without clamping:

```text
A' = A + (B-A) * offsetBase1/100
B' = B + (A-B) * offsetBase2/100
```

Orngraver exposes both percentages independently.

For ordinary two-ancestor wave fills, form:

```text
M = (A'+B')/2
H = (A'-B')/2
P0 = M + H*y
```

Then add the raw local wave vector in the unit tangent frame of the midpoint
derivative. To zeroth order:

```text
P = M + H*y
    + unitTangent(M)*(sideScale*x)
    + leftNormal(unitTangent(M))*y
```

Higher derivatives use a binomial correction chain. Orngraver implements exact
positions but numerically approximates higher derivative frames.

Blend fills are separate. They directly interpolate the offset-adjusted
ancestors by ratio percent `R`:

```text
P = A' + (B'-A') * R/100
```

There is no wave-frame displacement for this kind. Ratio is not inherently
clamped to `[0,100]` in this formula.

## Object coordinate transform and affine transforms

There are two distinct transform layers. The first normalizes dimensions and
applies shape rotation: when the corresponding current-size flags are clear,
local x is multiplied by `width/baseWidth` and local y by `height/baseHeight`;
then it rotates with the cached sine/cosine of the shape-angle field.
Orngraver does not expose separate base/current size pairs, so its width,
height, and angle are already the effective post-normalization values.

Object-transform defaults are:

```text
rotation:      0 degrees; sin/cos = 0/1
shift:         0,0
scale percent: 100,100
center mode:   default (inherited)
center:        0,0
```

Scaling multiplies coordinates by the percentage fields times `0.01`; negative
or zero percentages are not clamped. Rotation uses the usual 2D rotation
matrix. Shift adds the translation. Skew uses the original x and y
simultaneously:

```text
x' = x + tan(skewXdeg) * y
y' = y + tan(skewYdeg) * x
```

The coupled inverse uses denominator `1-tan(skewXdeg)*tan(skewYdeg)`. Position
transform order is: de-center, scale, skew, rotate, shift, then re-center.
Derivative vectors receive only scale, skew, and rotate. Orngraver does not
expose skew or separate x/y scale.

The default transform center is inherited: recursively obtain the parent's base
center and then apply the parent's position transform. Explicit center fields
are used only when center mode selects an explicit center. Orngraver's
center-defined line mode and ellipse/rectangle/spiral guides return the object
center; other line-definition modes can use an endpoint or the endpoint
midpoint, but those modes are not exposed in Orngraver.

## Repeat behavior

Repeated affine copies use additive percentages:

```text
scale(copy) = (100 + scaleStepPercent*copy)/100
rotation(copy) = rotateStepDegrees*copy
shift(copy) = (dx*copy, dy*copy)
```

not compounded scale factors. Guide copies pivot at the guide center. Motion
and fill copies pivot at the inherited base center after the parent copy's own
affine repeat transform, and that transformed center is passed onward to their
children.

Orngraver's repeat parameter steps are constant-increment cumulative changes:
each copy adds the same step to the unclamped cumulative parameter (for
unclamped fields this equals `base + copy_index*step`). Negative repeated
frequency, ratio, symmetry frequency, FM frequency, time delta, arc delta, line
width, and related nonnegative controls clamp to zero, but only when a nonzero
repeat step produced the negative value; an unmodified negative base value is
preserved. Phase, amplitude, side width, offsets, rotation, shift, scale, and
both edge-offset percentages are not clamped. Edge-offset percentage steps are
deliberately unclamped.

Repeat count is the total number of paths including the unmodified base. Copy
index `0` evaluates the unmodified path; each subsequent index applies the
constant-increment step before evaluation.

### Repeat parameter steps by kind

For one-ancestor motions:

| kinds | repeat parameter steps exposed |
|---|---|
| smooth wave, zigzag star, notched steps | frequency, phase, height scale, x/y local translation, direction angle |
| coils, figure eight, saw, brace loops, petals | the simple wave steps plus side width scale |
| polygon chords | frequency, phase, x/y local translation |
| parallel offset | x/y local translation only |

For two-ancestor fills:

| kinds | repeat parameter steps exposed |
|---|---|
| smooth weave, polygon, zigzag, notched fills | frequency, phase, and the two base offsets |
| coils, figure eight, saw, brace loops, petals fills | frequency, phase, base offsets, and side width scale |
| blend | ratio and the two base offsets |

Symmetry frequency/phase and frequency-modulation amount, frequency, and phase
repeat steps are exposed only for waveform families where the effect fields are
active.

Guide repeat controls cover the linearly repeated fields for each kind:
frequency and phase only where frequency is meaningful, height only for
amplitude-bearing motions, width only for side-width families, independent
across/along translation steps for movements, direction-angle steps for the
waveform families that expose them, edge-offset percentage steps for fills,
ratio only for blend fills, and symmetry/FM rhythm-effect steps for eligible
waveforms.

## Implemented rules and approximations

Implemented in `src/geometry.rs`:

* eccentric-anomaly conversion for ellipse arcs;
* center-angle parameter conversion for rectangle arcs;
* zero span for nonpositive ellipse/rectangle arc delta;
* center-defined line mode and spiral radius/angle equations;
* exact coefficient signs for figure eight, saw, brace loops, and petals;
* petal triangular wave with `cos theta` as its side coordinate;
* frequency modulation and mirrored symmetry-time formulas, including nonzero
  negative symmetry frequencies;
* zero-frequency fallback to `1` for notch/star/polygon in both motion and fill
  paths without clamping fractional nonzero frequencies;
* notch parity rule in both motion and fill paths;
* zigzag star's 90° phase shift, alternating `-1/+1` vertices, and final
  screen-space interpolation;
* polygon's negative phase-shifted vertex times and final-position
  interpolation;
* extrapolation of open parent frames for phase-shifted vertices outside
  `[0,1]`;
* unclamped edge-percentage interpolation;
* direct ratio/100 interpolation for blend fills;
* two-ancestor midpoint/half-gap plus unit-tangent/unit-normal position rule;
* constructor defaults frequency `1`, amplitude/height scale `1`, side scale
  `0`;
* constant-increment cumulative repeat parameter changes, including the
  conditional clamp of negative frequency/ratio only after a nonzero repeat
  modification, independent across/along movement translations, direction
  angle where exposed, unclamped fill edge-offset percentages, and the five
  symmetry/FM rhythm-effect steps for eligible waveforms;
* additive-percent object scaling rather than compounded scaling, with affine
  pivots inherited through each parent copy's transformed base center.

Remaining approximations and unexposed controls:

* sampling uses deterministic dense frequency-scaled sampling; adaptive
  curvature/line-width subdivision is not implemented;
* exact analytic derivative propagation and derivative-side choice at waveform
  and rectangle discontinuities are approximated numerically; open-base
  extrapolation is piecewise-linear in the densely resampled parent rather than
  a recursive analytic continuation of the base primitive;
* non-percentage ancestor-offset modes are not exposed in the UI;
* nonlinear quadratic/root/sinusoidal repeat progressions are not exposed in
  the repeat UI;
* arbitrary construction-time windows (`timeBeg`/`timeDelta`) default to the
  full `0..100%` interval and are not exposed;
* skew, custom transform-center modes, endpoint-defined line modes, and
  separate x/y object-scale controls are not exposed; the single scale step is
  applied uniformly.
