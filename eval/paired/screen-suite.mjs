import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { once } from 'node:events';
import { createRequire } from 'node:module';
import { release } from 'node:os';
import { resolve } from 'node:path';

export async function suite(root) {
  const desktop=resolve(root,'apps/desktop');
  const require=createRequire(resolve(desktop,'package.json'));
  const channel=process.env.NEXA_PLAYWRIGHT_CHANNEL==='msedge'?'msedge':'chromium';
  const open=()=>require('playwright').chromium.launch({channel:channel==='msedge'?channel:undefined});
  const probe=await open(), version=probe.version();
  await probe.close();
  const tasks=['menu','scroll','resume','rotate'];
  const repeats=6;
  return {
    domain:'remote',tasks,repeats,model:'none',budget:'8-serialized-pulls-no-pacing',
    environment:[process.platform,process.arch,release(),channel,version,process.version].join('-'),
    arms:['jpeg','avc-negotiated'],
    sources:['apps/desktop/src/features/remote/RemoteScreen.tsx','apps/desktop/src/features/remote/screenVideo.ts',
      'apps/desktop/src/lib/screenCaptureFrame.ts'],
    adapter:['apps/desktop/package-lock.json'],
    collect:async()=>{
      // Bundle the shipping functions from this checkout. A deliberately
      // small HTTP fixture substitutes for Tauri, authentication and grants.
      const bundle=await require('esbuild').build({
        stdin:{resolveDir:desktop,contents:[
          "import {pairedScreenTransport} from './src/features/remote/RemoteScreen.tsx';",
          "import {PickerEncoder} from './src/features/remote/screenVideo.ts';",
          "import {encodeScreenCaptureFrame} from './src/lib/screenCaptureFrame.ts';",
          "window.lab={pairedScreenTransport,PickerEncoder,encodeScreenCaptureFrame};",
        ].join('\n')},
        bundle:true,format:'iife',platform:'browser',write:false,jsx:'automatic',
        define:{'import.meta.env':'{}','process.env.NODE_ENV':'"production"'},
        loader:{'.css':'empty'},logLevel:'silent',
      });
      const browser=await open();
      assert.equal(browser.version(),version);
      const sender=await browser.newPage(),viewer=await browser.newPage();
      let origin,trial;
      const server=createServer(async(req,res)=>{
        if(req.method==='GET' && req.url==='/') {
          res.writeHead(200,{'Content-Type':'text/html'}).end('<!doctype html><body></body>');
          return;
        }
        if(req.headers.origin!==origin || req.method!=='POST' || req.url!=='/pull' || !trial || trial.frames.length>=8){
          res.writeHead(403).end();
          return;
        }
        try {
          let body='';
          for await(const part of req) body+=part;
          const {knownFrameId,acceptVideo}=JSON.parse(body);
          const i=trial.frames.length;
          const video=acceptVideo==='avc1.42E01F';
          const encoded=await sender.evaluate(args=>window.lab.render(args),{
            task:trial.task,i,video,continuation:i>0 && knownFrameId===String(i),
          });
          trial.frames.push({bytes:Buffer.from(encoded.base64,'base64').length,
            codec:encoded.codec||'jpeg',key:encoded.keyFrame??null});
          res.setHeader('Content-Type','application/json');
          res.end(JSON.stringify({sessionId:'synthetic',frameId:String(i+1),controlAvailable:false,
            [encoded.codec?'video':'image']:encoded}));
        } catch { res.writeHead(500).end(); }
      });
      server.listen(0,'127.0.0.1');
      await once(server,'listening');
      origin='http://127.0.0.1:'+server.address().port;
      try {
        for(const page of [sender,viewer]) {
          await page.goto(origin);
          await page.addScriptTag({content:bundle.outputFiles[0].text});
        }
        await sender.evaluate(()=>{
          const surface=document.createElement('canvas'), scratch=document.createElement('canvas');
          let encoder;
          window.lab.render=async ({task,i,video,continuation})=>{
            if(i===0) {
              encoder?.reset();
              encoder=new window.lab.PickerEncoder();
            }
            const portrait=task==='rotate' && i>=4;
            surface.width=portrait?360:640;
            surface.height=portrait?640:360;
            const c=surface.getContext('2d');
            c.fillStyle='#121821';
            c.fillRect(0,0,surface.width,surface.height);
            const active=task==='scroll'?7-i:task==='resume'?(i+4)%8:i;
            for(let j=0;j<8;j++) {
              const y=24+j*40;
              c.fillStyle=j===active?'#eceefa':'#1d2632';
              c.fillRect(12,y,surface.width-24,34);
              c.fillStyle=j===active?'#162334':'#d0e0ff';
              c.font='16px sans-serif';
              const index=task==='scroll'?j+i:j;
              c.fillText('Workspace item '+(index+1),49,y+23);
              c.fillStyle='#6390b5';
              c.fillRect(240,y+8,(index%5+1)*17,18);
            }
            const unit=video && await encoder.encode(surface,continuation);
            if(unit) return unit;
            const jpeg=window.lab.encodeScreenCaptureFrame(surface,surface.width,surface.height,scratch);
            return {base64:jpeg.base64,width:scratch.width,height:scratch.height,mimeType:'image/jpeg'};
          };
        });
        const results=[];
        for(let repeat=1;repeat<=repeats;repeat++) for(const task of tasks) {
          const order=['baseline','candidate'];
          if((repeat+tasks.indexOf(task))%2===0) order.reverse();
          for(const arm of order) {
            trial={task,frames:[]};
            const trace=await viewer.evaluate(async ({arm,task})=>{
              const capabilities=['screen-view-v2'];
              if(arm==='candidate') capabilities.push('screen-avc-pull-v1');
              const transport=window.lab.pairedScreenTransport({
                paired:{manifest:{capabilities}},
                rpc:async (method,params)=>{
                  if(method!=='screen.pull') throw new Error('Unexpected operation');
                  const response=await fetch('/pull',{method:'POST',body:JSON.stringify(params)});
                  if(!response.ok) throw new Error('Fixture transport failure');
                  return response.json();
                },
              },true);
              const frames=[];
              let known;
              const start=performance.now();
              const elapsed=()=>Math.round((performance.now()-start)*10)/10;
              try {
                for(let i=0;i<8;i++) {
                  if(task==='resume' && i===4) transport.resetVideo();
                  const next=await transport.frame(known);
                  known=next.frameId;
                  let canvas=next.videoCanvas;
                  if(next.image) {
                    const img=new Image();
                    img.src='data:image/jpeg;base64,'+next.image.base64;
                    await img.decode();
                    canvas=document.createElement('canvas');
                    canvas.width=img.naturalWidth;
                    canvas.height=img.naturalHeight;
                    canvas.getContext('2d').drawImage(img,0,0);
                  }
                  const c=canvas.getContext('2d');
                  const probes=Array.from({length:8},(_,j)=>c.getImageData(24,40+j*40,1,1).data[0]);
                  frames.push({probes,w:canvas.width,h:canvas.height,elapsed:elapsed(),id:known,
                    session:next.sessionId,controlAvailable:next.controlAvailable,hasObservation:!!next.observationId});
                }
                return {frames,elapsed:elapsed()};
              } finally {transport.resetVideo();}
            },{arm,task});
            trace.frames.forEach((frame,index)=>Object.assign(frame,trial.frames[index]));
            results.push({arm,repeat,task,trace});
          }
        }
        return results;
      } finally {
        server.close();
        await browser.close();
      }
    },
  };
}
