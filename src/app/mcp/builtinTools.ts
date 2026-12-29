import { gitTools } from "./gitTools";
import { defineBuiltinTools } from "./builtinToolCatalog";

// Only static imports from trusted host sources belong here. Installed
// packages, plugin manifests and UI command registrations have no input.
export const builtinTools = defineBuiltinTools(gitTools);
