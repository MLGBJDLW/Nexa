import { invoke } from '@tauri-apps/api/core';
import { cachedModelChoices } from './modelChoices';

export const desktopModelChoices = cachedModelChoices((connectionId, probe) =>
  invoke('model_choices_cmd', {connectionId, model: probe?.model}));
