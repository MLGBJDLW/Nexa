import { test, expect } from '@playwright/test';
import { createServer } from 'node:http';
import { once } from 'node:events';

// Use independent browser contexts with a real HTTP socket. Only synthetic
// canvas pixels travel over the loopback. No capture, grants or real users.
test('paired AVC decodes moving frames, resets a missing reference and falls back on decoder error', async ({browser, page}) => {
  await page.goto('/e2e/fixtures/device-screen.html');
  const origin = new URL(page.url()).origin;
  const sender = await browser.newPage();
  await sender.goto(page.url());
  const supported = await sender.evaluate(async () => {
    const codec = 'avc1.42E01F';
    return typeof VideoEncoder !== 'undefined' && typeof VideoDecoder !== 'undefined' &&
      (await VideoEncoder.isConfigSupported({codec,width:320,height:180,framerate:2,
        bitrate:1_600_000,latencyMode:'realtime',avc:{format:'annexb'}})).supported &&
      (await VideoDecoder.isConfigSupported({codec,optimizeForLatency:true})).supported;
  });
  if (process.env.NEXA_REQUIRE_AVC) expect(supported).toBe(true);
  test.skip(!supported, 'AVC is optional in this browser.');
  await sender.evaluate(async () => {
    const path = '/src/features/remote/screenVideo.ts';
    const {PickerEncoder} = await import(path);
    const encoder = new PickerEncoder();
    const canvas = document.createElement('canvas');
    canvas.width = 320;
    canvas.height = 180;
    const ctx = canvas.getContext('2d')!;
    (window as any).encode = async (n:number, delta:boolean) => {
      ctx.fillStyle = '#202020';
      ctx.fillRect(0,0,320,180);
      ctx.fillStyle = 'white';
      ctx.fillRect(n*10,0,10,180);
      return encoder.encode(canvas,delta);
    };
  });
  const keyFrames: number[] = [];
  let bytes = 0;
  let sent = 0;
  let stills = 0;
  const server = createServer(async (req,res) => {
    if (req.method !== 'POST' || req.headers.origin !== origin || req.url !== '/pull') {
      res.writeHead(403).end();
      return;
    }
    res.setHeader('Access-Control-Allow-Origin', origin);
    try {
      let body = '';
      for await (const part of req) body += part;
      const {knownFrameId,acceptVideo} = JSON.parse(body);
      const frame = {sessionId:'fixture',frameId:String(sent+1),controlAvailable:false};
      if (acceptVideo !== 'avc1.42E01F') {
        stills++;
        res.end(JSON.stringify({...frame,image:{mimeType:'image/jpeg',width:1,height:1,base64:'/9j/'}}));
        return;
      }
      const continuation = knownFrameId === String(sent);
      sent++;
      const video = await sender.evaluate(([n,delta]) => (window as any).encode(n,delta),[sent,continuation]);
      if (!video) throw new Error('AVC encoder declined the negotiated format.');
      if (video.keyFrame) keyFrames.push(sent);
      bytes += Buffer.from(video.base64,'base64').length;
      if (sent === 13) video.base64 = 'broken';
      res.end(JSON.stringify({...frame,video}));
    } catch (error) {
      console.error('Synthetic screen pull failed', sent, error);
      res.writeHead(500).end();
    }
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  try {
    const address = server.address();
    if (!address || typeof address === 'string') throw new Error('No test socket');
    const result = await page.evaluate(async (port) => {
      const path = '/src/features/remote/RemoteScreen.tsx';
      const {pairedScreenTransport} = await import(path);
      const client = {
        paired:{manifest:{capabilities:['screen-view-v2','screen-avc-pull-v1']}},
        rpc: async (method: string, params: unknown) => {
          if (method !== 'screen.pull') throw new Error('Unexpected screen action');
          const response = await fetch('http://127.0.0.1:'+port+'/pull',{method:'POST',body:JSON.stringify(params)});
          if (!response.ok) throw new Error('Paired frame unavailable');
          return response.json();
        },
      };
      const transport = pairedScreenTransport(client,true);
      let known;
      let matched = 0;
      for (let i=1;i<=12;i++) {
        if (i === 6) transport.resetVideo();
        const next = await transport.frame(known);
        const pixels = next.videoCanvas?.getContext('2d');
        if (next.controlAvailable !== false || next.observationId) throw new Error('Video granted control');
        if (pixels?.getImageData(i*10+5,70,1,1).data[0] > 200 && pixels.getImageData(0,70,1,1).data[0] < 100) matched++;
        known = next.frameId;
      }
      const failed = await transport.frame(known).then(()=>false,()=>true);
      const fallback = await transport.frame(known);
      transport.resetVideo();
      return {matched,failed,jpeg:fallback.image?.mimeType};
    },address.port);
    console.log(JSON.stringify({sent,bytes,keyFrames,stills,...result}));
    expect(result).toEqual({matched:12,failed:true,jpeg:'image/jpeg'});
    expect(keyFrames).toEqual(expect.arrayContaining([1,6]));
    expect(stills).toBe(1);
  } finally {
    server.close();
    await sender.close();
  }
});

test('legacy screen pulls preserve their conditional JPEG request without a codec offer', async ({page}) => {
  await page.goto('/e2e/fixtures/device-screen.html');
  const result = await page.evaluate(async () => {
    const path = '/src/features/remote/RemoteScreen.tsx';
    const {pairedScreenTransport} = await import(path);
    const sent: unknown[] = [];
    const transport = pairedScreenTransport({paired:{manifest:{capabilities:['screen-view-v2']}},
      rpc:async (method:string,params:unknown)=>{sent.push([method,params]);return {active:false};}},true);
    await transport.frame('old');
    return sent;
  });
  expect(result).toEqual([['screen.pull',{knownFrameId:'old'}]]);
});
