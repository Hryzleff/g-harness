import type { TranslationDictionary } from "../base";
import { esESMessages } from "./es-ES";

/**
 * Latin American Spanish (`es-419`).
 * Shares neutral Spanish base copy with `es-ES` and overrides every regional
 * term (`Configuración`, `Agregar`, `Eliminar`, `Celular`, `Presiona`, `Costo`,
 * `Ingresar`, `Verificar`, `Bóveda`, etc.) for natural Latin American usage.
 */
export const es419Messages: TranslationDictionary = {
  ...esESMessages,

  // --- Common & navigation ---
  "common.delete": "Eliminar",
  "topbar.projectSettings": "Configuración del proyecto",
  "topbar.goalTooltip": "El objetivo de la sesión se incluye en el contexto del sistema · haz clic para editar",
  "topbar.clearGoal": "Limpiar objetivo de la sesión",
  "topbar.settingsAndSecurity": "Configuración y seguridad",

  "sidebar.emptyProjects": "Crea un proyecto para vincular carpetas, reglas y habilidades.",
  "sidebar.noProjectChats": "Aún no hay chats en este proyecto.",
  "sidebar.nothingFound": "No se encontró nada.",
  "sidebar.settings": "Configuración",
  "sidebar.projectSettings": "Configuración del proyecto",
  "sidebar.projectSettingsAria": "Configuración del proyecto {name}",

  "contextMenu.projectSettings": "Configuración del proyecto",
  "contextMenu.deleteProject": "Eliminar proyecto",
  "contextMenu.deleteChat": "Eliminar chat",
  "contextMenu.renameProjectDescription": "Se muestra en la barra lateral y en el encabezado.",
  "contextMenu.renameChatDescription": "Reemplaza el título automático de este chat.",
  "contextMenu.deleteProjectTitle": "¿Eliminar proyecto?",
  "contextMenu.deleteChatTitle": "¿Eliminar chat?",
  "contextMenu.deleteProjectDescription":
    "Se eliminarán “{name}” y sus reglas, habilidades y vínculos. Los chats se conservarán como chats independientes.",
  "contextMenu.deleteChatDescription":
    "Se eliminará “{name}” junto con todo su historial de mensajes.",

  "protocols.googleGemini.description":
    "API nativa de Gemini: instrucciones del sistema, configuración de seguridad y solicitudes multimodales.",

  // --- Store toasts & errors ---
  "store.deleteProjectError": "No se pudo eliminar el proyecto",
  "store.addProjectFolderError": "No se pudo agregar la carpeta",
  "store.importProjectSkillSuccess": "Habilidad “{name}” importada",
  "store.deleteProjectSkillSuccess": "Habilidad eliminada",
  "store.deleteProjectSkillError": "No se pudo eliminar la habilidad",
  "store.refreshMaskingError": "No se pudo cargar la configuración de enmascarado",
  "store.saveMaskingError": "No se pudo guardar la configuración de enmascarado",
  "store.deletePromptSuccess": "Prompt eliminado",
  "store.deletePromptError": "No se pudo eliminar el prompt",
  "store.goalCleared": "Objetivo de la sesión eliminado",
  "store.connectionAdded": "Conexión agregada",
  "store.deleteConnectionSuccess": "Conexión eliminada",
  "store.deleteConnectionError": "No se pudo eliminar la conexión",
  "store.warmSpareError": "No se pudo guardar la configuración del motor en segundo plano",
  "store.goalUsageHint": "Ingresa /goal <texto del objetivo>",
  "store.btwPromptTitle": "Ingresa una pregunta después del comando",
  "store.oraclePromptTitle": "Ingresa una pregunta después de /oracle",
  "store.planPromptTitle": "Describe la tarea después de /plan",
  "store.deleteSessionSuccess": "Chat eliminado",
  "store.deleteSessionError": "No se pudo eliminar el chat",
  "store.healthcheckFailedDetail": "Verificación fallida",
  "store.healthcheckError": "Error en la verificación",
  "store.mcpServerAdded": "Servidor MCP agregado",
  "store.deleteMcpServerSuccess": "Servidor MCP eliminado",
  "store.deleteMcpServerError": "No se pudo eliminar el servidor MCP",
  "store.refreshRuntimeError": "No se pudo verificar el estado del motor",
  "palette.empty": "No se encontró nada.",
  "palette.actionSettings": "Abrir configuración",

  // --- Chat & preview ---
  "activity.hiddenBySetting": "El registro de actividad está oculto en la configuración.",
  "chat.approval.toolTitle": "La herramienta “{tool}” requiere aprobación",
  "preview.viewport.tablet": "Tablet (768px)",
  "preview.viewport.mobile": "Celular (390px)",
  "preview.emptyHint":
    "Abre un archivo HTML local desde el chat, ingresa arriba la URL de un servidor localhost o pídele al agente que muestre una página HTML.",
  "preview.invalidUrl": "Ingresa una URL http:// o https:// válida",

  "composer.model.empty": "No se encontraron modelos.",
  "composer.model.configure": "Administrar conexiones",
  "composer.mcp.disabledInSettings": "{name} · desactivado en configuración",
  "composer.mcp.manage": "Administrar conectores",
  "composer.skills.openProjectSettings": "Abrir configuración del proyecto",
  "composer.skills.openSettings": "Abrir configuración",
  "composer.skills.toggleError": "No se pudo cambiar la habilidad “{name}”",
  "composer.context.projectSettings": "Configuración del proyecto",
  "composer.context.noFoldersAttached": "Aún no hay carpetas vinculadas.",
  "composer.context.addFolder": "Agregar carpeta…",
  "composer.worktree.confirmDiscard": "Haz clic nuevamente para descartar el worktree",
  "composer.worktree.loadingStatus": "Verificando estado del worktree…",

  "context.stats.cost": "Costo de la sesión",
  "empty.connect.description":
    "Agrega un proveedor, Base URL y modelo. La configuración se guarda localmente en SQLite.",
  "empty.connect.action": "Agregar conexión",
  "message.proposal.appliedSummary":
    "Aplicado: {count} {items}. Los cambios se guardaron y se aplicarán en el siguiente turno.",

  // --- Vault, export, diff ---
  "dlp.vault.pillTitle": "Bóveda de privacidad",
  "dlp.vault.add": "Agregar",
  "dlp.vault.remove": "Quitar de la bóveda",
  "dlp.vault.addError": "No se pudo agregar el término protegido",
  "dlp.vault.removeError": "No se pudo quitar la entrada de la bóveda",
  "chat.export.vaultNotice": "Este chat tiene {count} valores protegidos en su bóveda local.",
  "chat.export.unmaskedDescription": "Restaurar los valores sensibles originales desde la bóveda local.",
  "chat.diff.deleted": "Eliminado",
  "chat.diff.commentPlaceholder": "Agrega un comentario para el agente…",

  // --- MCP ---
  "mcp.panel.description": "Servidores MCP externos de la configuración y agregados manualmente.",
  "mcp.action.add": "Agregar",
  "mcp.empty.description":
    "Agrega un comando stdio o un endpoint HTTP. Las herramientas integradas se configuran en Configuración.",
  "mcp.empty.addButton": "Agregar servidor MCP",
  "mcp.card.delete": "Eliminar",
  "mcp.card.checking": "Verificando",
  "mcp.card.check": "Verificar",
  "mcp.status.checking": "verificando",
  "mcp.status.offline": "desconectado",
  "mcp.status.unknown": "sin verificar",
  "mcp.manager.emptyDescription":
    "Agrega un comando stdio, un endpoint HTTP o importa JSON. La detección automática está desactivada.",
  "mcp.import.descriptionSuffix":
    ". Los servidores se agregan solo manualmente, sin detección automática de archivos.",

  // --- Models ---
  "models.toast.nameAndModelRequired": "Ingresa un nombre y agrega al menos un modelo",
  "models.providers.description":
    "Una sola clave API. Base URL, protocolo, catálogo de modelos y ventanas de contexto se administran automáticamente.",
  "models.preset.ollamaNoKeyHint":
    "Ollama local no necesita clave. Después de conectar, haz clic en “Actualizar modelos”.",
  "models.preset.endpointHint": "Los modelos y ventanas de contexto se obtienen automáticamente del endpoint.",
  "models.form.addModelPlaceholder": "Agregar ID de modelo manualmente",
  "models.form.noModels": "Agrega modelos manualmente o cárgalos desde el endpoint.",
  "models.form.nothingFound": "No se encontró nada.",
  "models.list.deleteAria": "Eliminar {name}",
  "models.list.empty": "Aún no hay conexiones. Agrega un proveedor y un modelo.",

  // --- Skills ---
  "skills.editor.errorNameRequired": "Ingresa un nombre para la habilidad.",
  "skills.editor.namePlaceholder": "p. ej., Revisión de código",

  // --- Settings ---
  "settings.title": "Configuración",
  "settings.network.save": "Guardar configuración de red",
  "settings.network.savedToast": "Configuración de red y proxy guardada",
  "settings.network.saveError": "No se pudo guardar la configuración de red",
  "settings.action.delete": "Eliminar",
  "settings.appearance.language.description":
    "Idioma de menús, configuración y controles del chat. Se aplica al instante y se guarda en SQLite.",
  "settings.appearance.presets.label": "Preconfiguraciones",
  "settings.behavior.budget.description":
    "Muestra una alerta cuando el costo acumulado registrado supera este umbral.",
  "settings.usage.description": "Consumo total de tokens y costo acumulado en todos los chats locales.",
  "settings.usage.totalCost": "Costo total",
  "settings.masking.reversible.label": "Bóveda local reversible",
  "settings.masking.reversible.description":
    "Reemplaza correos, teléfonos, IDs y entidades por {{TOKEN_1}} para modelos en la nube y restaura los valores reales localmente. Los secretos siempre permanecen ocultos en un solo sentido.",
  "settings.masking.smartEntities.description":
    "Detecta nombres, empresas, marcas, ciudades, montos y contratos en tu CPU fuera de bloques de código (requiere bóveda reversible y modelo local).",
  "settings.masking.smartCard.byomToggle": "Agregar modelo propio (BYOM)",
  "settings.masking.smartCard.httpNameLabel": "Nombre del endpoint",
  "settings.masking.smartCard.httpNotice":
    "Modo red: envía los fragmentos de texto a este endpoint HTTP en lugar de ejecutarse sin conexión en CPU.",
  "settings.masking.smartCard.saveHttp": "Guardar endpoint",
  "settings.masking.smartCard.saveHttpSuccess": "Endpoint Presidio guardado",
  "settings.masking.smartCard.saveHttpError": "No se pudo guardar el endpoint Presidio",
  "settings.masking.smartCard.testSample":
    "Contrato #48/2026 con Acme S.A. Contacto: Sofía Morales, Ciudad de México.",
  "settings.masking.smartCard.testPlaceholder": "Ingresa un texto de ejemplo para previsualizar el enmascarado…",
  "settings.network.encryptionLabel": "Secretos y bóveda en reposo",
  "settings.runtime.piCard.check": "Verificar",
  "settings.runtime.updates.checking": "Verificando…",
  "settings.automations.add": "Agregar tarea programada",
  "settings.automations.deleteAria": "Eliminar tarea programada",
  "settings.automations.deletedToast": "Tarea programada eliminada",

  // --- Project settings ---
  "project.masking.personalId.description":
    "Secuencias largas de dígitos: identificación fiscal, documentos de identidad y números de registro",
  "project.masking.reversible.label": "Bóveda local reversible",
  "project.masking.smartEntities.description":
    "Detectar nombres, empresas, marcas, ciudades, montos y contratos localmente en CPU (instala un modelo en Configuración → Enmascarado)",
  "project.headerTitle": "Configuración del proyecto",
  "project.general.deleteAria": "Eliminar proyecto",
  "project.profile.connectionDescription": "“Igual que global” mantiene la conexión global.",
  "project.profile.thinkingDescription": "“Igual que global” usa el nivel global.",
  "project.profile.executionDescription": "“Igual que global” usa el modo global.",
  "project.profile.builtinDescription":
    "“Heredar” mantiene la política global; “Activada” y “Desactivada” la sobrescriben en este proyecto.",
  "project.folders.add": "Agregar carpeta",
  "project.customizations.note":
    "Si las reglas superan el límite, los archivos locales grandes se reemplazan automáticamente por punteros de ruta. Las habilidades se cargan progresivamente (solo nombre y descripción).",
  "project.rules.inheritDescription": "Las reglas globales se agregan después de las del proyecto.",
  "project.skills.delete": "Eliminar",
  "project.skills.deleteAria": "Eliminar habilidad {name}",
  "project.mcp.empty":
    "No se encontraron servidores MCP. Las conexiones se agregan manualmente; no hay importación automática.",
};
