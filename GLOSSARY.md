# kaku

kaku (かく) composes an output tree from a source tree using one yaml file of ordered rules and user-defined transforms.

## Language

**Source tree**:
The directory kaku reads from. May hold material that should never ship.
_Avoid_: Input repo, origin

**Output tree**:
The directory kaku writes. Built to match what the rules select, and nothing else.
_Avoid_: Build dir, dist, target

**Rule**:
One entry in the ordered rule list. Rules are applied top to bottom to the working set.
_Avoid_: Step, directive

**Working set**:
The files currently selected for the output tree while rules are applied in order. Starts empty.
_Avoid_: File list, manifest

**Introducer**:
A rule (`include` or `exclude`) that adds files to, or removes files from, the working set. The only rules that can bring a source file into the working set.
_Avoid_: Filter, selector

**Transform**:
A user-defined command (named in the yaml) that creates new files from files already in the working set, replacing its inputs with its outputs. A transform never brings in a file the working set lacks.
_Avoid_: Converter, builder, plugin

**Mapping**:
A rule's optional rewrite of destination path, so the output layout can differ from the source layout.
_Avoid_: Rename, redirect

**Idempotent build**:
Running kaku again on an unchanged source tree produces a byte-identical output tree.
_Avoid_: Incremental build, cached build
