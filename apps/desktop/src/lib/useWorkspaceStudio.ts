import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useDeveloperMode, hasDeveloperModePreference } from './developerMode';

export function useWorkspaceStudio(projectId?: string | null) {
  const [manual, setManual] = useDeveloperMode();
  const [repository, setRepository] = useState<string | null>(null);
  const explicit = hasDeveloperModePreference();
  useEffect(() => {
    if (!projectId || explicit) return;
    let current = true;
    void invoke<boolean>('project_has_git_workspace', { projectId })
      .then((found) => {
        if (current) setRepository(found ? projectId : null);
      })
      .catch(() => {
        if (current) setRepository(null);
      });
    return () => {
      current = false;
    };
  }, [projectId, explicit]);
  return [explicit ? manual : Boolean(projectId && repository === projectId), setManual] as const;
}
