import { createContext, useCallback, useContext, useMemo, useState, type ReactNode } from 'react';
import { ComputerUseController } from './ComputerUseController';

interface Bar { owner:string; collapsed:boolean }
interface Activity {
  bar:Bar|null;
  mic:boolean;
  setMic:(value:boolean)=>void;
  setComposer:(value:boolean)=>void;
  setBar:React.Dispatch<React.SetStateAction<Bar|null>>;
}
const FastContext=createContext<Activity|null>(null);
export function useFastActivity() {
  const activity=useContext(FastContext);
  if(!activity)throw new Error('Fast needs the desktop layout');
  return activity;
}

export function FastWorkspaceProvider({children}:{children:ReactNode}) {
  const [bar,setBar]=useState<Bar|null>(null);
  const [mic,setMic]=useState(false);
  const [composer,setComposer]=useState(false);
  const value=useMemo(()=>({bar,setBar,mic,setMic,setComposer}),[bar,mic]);
  const onCollapse=useCallback((collapsed:boolean)=>setBar(old=>old && {...old,collapsed}),[]);
  const onClose=useCallback(()=>setBar(null),[]);
  return <FastContext.Provider value={value}>
    {children}
    {bar && <ComputerUseController key={bar.owner} {...bar} onClose={onClose} onCollapse={onCollapse}
      composerDictating={composer} onDictationChange={setMic}/>}
  </FastContext.Provider>;
}
