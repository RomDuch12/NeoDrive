"""
Validation croisée des opérations du programme.
Détecte les problèmes potentiels avant la génération.
"""

from typing import List
from src.core.program_model import ProgramModel
from src.core.tool_library import ToolLibrary
from src.operations.registry import OperationRegistry


class ValidationMessage:
    """Un message de validation."""
    WARN = "warn"
    ERROR = "error"
    INFO = "info"

    def __init__(self, level: str, op_index: int, op_name: str, message: str):
        self.level = level
        self.op_index = op_index
        self.op_name = op_name
        self.message = message

    def __repr__(self):
        prefix = {"warn": "⚠", "error": "✗", "info": "ℹ"}.get(
            self.level, "?")
        return f"{prefix} [{self.op_name}] {self.message}"


def _nombre(valeur) -> float:
    try:
        return float(valeur or 0)
    except (TypeError, ValueError):
        return 0.0


def outil_trop_gros(op, tool_library: ToolLibrary) -> List[str]:
    """Les formes intérieures plus étroites que l'outil qui les usine:
    la commande ou le tracé ne peut pas les faire à la cote."""
    from src.core.sim_cycles import _diametre_coupe
    p = op.params or {}

    def diametre(outil_id) -> float:
        outil = tool_library.get_tool(outil_id) if outil_id else None
        return _diametre_coupe(outil) if outil else 0.0

    d = diametre(op.tool_id)
    genre = op.operation_type
    if genre == "trace":
        from src.operations.trace import Trace
        if d <= 0 or p.get('manual_seq'):
            return []
        perdus, total = Trace.contours_perdus(
            dict(p, _diametre_outil=d), op.x, op.y, op.points)
        if not perdus:
            return []
        return [f"{perdus} contour(s) sur {total} ne seront PAS usinés: "
                f"l'outil Ø{d:g} n'y entre pas"]
    tailles = []                        # (ce que c'est, cote, Ø outil)
    if genre == "poche_rectangle" or (
            genre == "decoupe_rectangle" and p.get('side') == "Inside"):
        tailles.append(("largeur", min(_nombre(p.get('width_x')),
                                       _nombre(p.get('width_y'))), d))
    elif genre == "poche_cercle" or (
            genre in ("decoupe_cercle", "helice")
            and p.get('side', "Inside") == "Inside"):
        tailles.append(("Ø", _nombre(p.get('diameter')), d))
    elif genre == "percage_fraise":
        trous = [_nombre(p.get('diameter'))]
        if p.get('diametres_par_point') and op.points:
            trous = [_nombre(pt.get('diameter')) or trous[0]
                     for pt in op.points]
        tailles.append(("Ø", min(trous), d))
        if p.get('head_milling'):
            tailles.append(("Ø de tête", _nombre(p.get('head_diameter')),
                            diametre(p.get('head_tool_id')) or d))
    return [f"Outil Ø{outil:g} plus gros que la forme ({nom} {cote:g})"
            for nom, cote, outil in tailles
            if 0 < cote < outil - 1e-6]


def validate_program(program: ProgramModel,
                     tool_library: ToolLibrary) -> List[ValidationMessage]:
    """Exécute toutes les validations croisées.
    Retourne une liste de ValidationMessage triée par gravité."""
    messages = []

    for i, op in enumerate(program.operations):
        if not op.enabled:
            continue
        try:
            op_class = OperationRegistry.get(op.operation_type)
        except KeyError:
            messages.append(ValidationMessage(
                ValidationMessage.ERROR, i, op.name,
                f"Type d'opération inconnu: {op.operation_type}"))
            continue

        # 1. Outil requis mais non sélectionné
        if op_class.REQUIRES_TOOL and not op.tool_id:
            messages.append(ValidationMessage(
                ValidationMessage.ERROR, i, op.name,
                "Aucun outil sélectionné"))
            continue

        # 2. Outil référencé inexistant
        if op.tool_id and op.tool_id not in tool_library.tools:
            messages.append(ValidationMessage(
                ValidationMessage.ERROR, i, op.name,
                f"Outil introuvable: {op.tool_id}"))
            continue

        tool = tool_library.get_tool(op.tool_id) if op.tool_id else None

        # 3. Profondeur > capacité outil (params + profondeurs par point)
        if tool and tool.max_depth > 0:
            depths = []
            try:
                depths.append(float(op.params.get('depth', 0) or 0))
            except (TypeError, ValueError):
                pass
            for pt in op.points:
                pd = pt.get('depth')
                if pd is None:
                    continue
                try:
                    depths.append(float(pd))
                except (TypeError, ValueError):
                    pass
            depth = max(depths) if depths else 0.0
            if depth > tool.max_depth:
                messages.append(ValidationMessage(
                    ValidationMessage.WARN, i, op.name,
                    f"Profondeur {depth:.1f}mm > max outil "
                    f"{tool.max_depth:.1f}mm"))

        # 3 bis. L'outil n'entre pas dans la forme
        try:
            for texte in outil_trop_gros(op, tool_library):
                messages.append(ValidationMessage(
                    ValidationMessage.WARN, i, op.name, texte))
        except Exception:
            pass                # (un paramètre illisible: dit plus bas)

        # 4. Ébavurage: outil ébav manquant
        if op.params.get('use_ebav', False):
            ebav_tool_id = op.params.get('ebav_tool_id', '')
            if not ebav_tool_id:
                messages.append(ValidationMessage(
                    ValidationMessage.WARN, i, op.name,
                    "Ébavurage activé mais aucun outil sélectionné"))
            elif ebav_tool_id not in tool_library.tools:
                messages.append(ValidationMessage(
                    ValidationMessage.ERROR, i, op.name,
                    f"Outil ébavurage introuvable: {ebav_tool_id}"))

        # 5. Multi-point sans points
        if op_class.SUPPORTS_MULTI_POINT and not op.points:
            if op.operation_type not in ("bpm",):
                messages.append(ValidationMessage(
                    ValidationMessage.INFO, i, op.name,
                    "Opération multi-point sans points définis"))

        # 6. Appel programme: fichier manquant
        if op.operation_type == "appel_programme":
            filepath = op.params.get('filepath', '')
            if not filepath:
                messages.append(ValidationMessage(
                    ValidationMessage.WARN, i, op.name,
                    "Chemin du programme externe non renseigné"))

        # 7. BPM: 2e outil taraudage manquant
        if op.operation_type == "bpm":
            bpm_mode = op.params.get('bpm_mode', '')
            if bpm_mode in ("Fraise + Taraudage", "Foret + Taraudage"):
                tool2_id = op.params.get('bpm_tool2_id', '')
                if not tool2_id:
                    messages.append(ValidationMessage(
                        ValidationMessage.WARN, i, op.name,
                        "Mode taraudage BPM sans 2e outil sélectionné"))

        # 8. Validation des paramètres via la classe d'opération
        param_errors = op_class.validate_params(op.params)
        for err in param_errors:
            messages.append(ValidationMessage(
                ValidationMessage.WARN, i, op.name, err))

    # Tri: errors first, then warnings, then info
    order = {ValidationMessage.ERROR: 0, ValidationMessage.WARN: 1,
             ValidationMessage.INFO: 2}
    messages.sort(key=lambda m: (order.get(m.level, 9), m.op_index))
    return messages
