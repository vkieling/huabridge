import { createContext, useContext } from "react";

import type { AreaId } from "./data/types";

/** Actions the shell owns but a screen's empty state may need. */
export interface AppActions {
  openSync: (areas?: AreaId[]) => void;
}

export const DEFAULT_SYNC_AREAS: AreaId[] = ["device", "activity", "sleep", "workouts", "files"];

export const AppActionsContext = createContext<AppActions>({
  openSync: () => {},
});

export function useAppActions(): AppActions {
  return useContext(AppActionsContext);
}
