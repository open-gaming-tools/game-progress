"""OGT Game Progress, layers 1 and 2: where an installed Steam game keeps its saves (from the
Ludusavi Manifest, with Windows paths placed in the game's Proton prefix) and what each session
changed in them (sizes and modification times only). Standard library only; nothing is written to
a save.

    from ogt_game_progress import GameProgress
    engine = GameProgress()
    engine.refresh(every_days=7)
    engine.session_start(367520)
    ...
    engine.session_end(367520)  # {"saved": True, "savesSeen": 2, "lastSaveAt": ...}
"""

from .engine import GameProgress
from .yaml_subset import ManifestFormatError

__all__ = ["GameProgress", "ManifestFormatError"]
__version__ = "0.1.0"
