/**
 * The source the application runs on.
 *
 * Lane H ships the deterministic mock. Lane W adds `tauri.ts` and switches this line (or reads a
 * build flag) once the Tauri commands exist; no screen changes then.
 */

import { mockSource } from "./mock";
import type { DataSource } from "./source";

export const dataSource: DataSource = mockSource;

export { MOCK_NOW, MOCK_TODAY } from "./mock";
export type { DataSource } from "./source";
export { DataSourceError, errorMessage } from "./source";
