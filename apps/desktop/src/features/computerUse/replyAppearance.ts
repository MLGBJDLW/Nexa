// Overlay edits have a deliberately small vocabulary. Match the entire
// utterance and an explicit reference to our reply. A document edit, quote,
// embedded command, raw CSS or ordinary "make it red" belongs to the agent.
export type Ink = 'black' | 'white' | 'blue' | 'green' | 'red' | 'yellow' | 'purple';
export interface ReplyLook {
  ink?: Ink;
  paper?: Ink;
  size?: 'large' | 'small';
}
export type OverlayEdit = { type: 'clear'; drawings: boolean } | { type: 'reset' } |
  { type: 'ink' | 'paper'; value: Ink } | { type: 'size'; value?: ReplyLook['size'] };

const tones: Record<string, Ink> = {
  红: 'red', 紅: 'red', 绿: 'green', 綠: 'green', 蓝: 'blue', 藍: 'blue',
  黑: 'black', 白: 'white', 黄: 'yellow', 黃: 'yellow', 紫: 'purple',
  red:'red', green:'green', blue:'blue', black:'black', white:'white', yellow:'yellow', purple:'purple',
};

export function overlayEdit(text: string): OverlayEdit | undefined {
  if (!text.trim() || text.length > 80 || /[\n\r]/u.test(text)) return;
  const s=text.trim().toLowerCase().replace(/[。.!！?？]+$/u,'').replace(/^(?:请|請|麻烦你|please )/u,'').trim();
  if (/^(?:(?:清除|清空|去掉|清掉|取消|移除)(?:屏幕上?的?|刚才的|nexa ?)?(?:标注|標註|指引|箭头|箭頭|高亮[线框]?|荧光笔标记)|(?:把|将)(?:屏幕上的|刚才的)?(?:标注|箭头|指引|高亮[线框]?)(?:去掉|清掉|清除)|(?:clear|dismiss|remove) (?:the |your |all )?(?:guides?|annotations?|arrows?|highlights?|on-screen hints?))$/u.test(s)) return {type:'clear',drawings:true};
  if (/^(?:(?:清除|清空|去掉|清掉|取消|移除)(?:屏幕上?的?|刚才的|nexa ?)?(?:回复气泡|提示气泡)|(?:把|将)(?:屏幕上的|刚才的)?回复气泡(?:去掉|清掉|清除)|(?:clear|dismiss|remove) (?:the |your )?reply bubble)$/u.test(s)) return {type:'clear',drawings:false};
  if (/^(?:(?:重置|恢复|還原)(?:回复|回答|气泡|提示)(?:的)?(?:样式|颜色|默认样式)|reset (?:the )?(?:reply|bubble|caption) style)$/u.test(s))return {type:'reset'};
  const zh=s.match(/^(?:把|将|將|让|讓)?(?:你(?:的)?|nexa ?|刚才的|这条)?(?:回复|回覆|回答|提示文字|提示气泡|回复气泡|气泡|氣泡)(?:的)?(背景色?|底色|字体|字體|文字|文字颜色|字|颜色)?(?:换成|設為|改成|改为|变成|用|调成|设置成|设为)?([红紅绿綠蓝藍黑白黄黃紫])色?$/u);
  const en=s.match(/^(?:make|turn|change|set) (?:the |your )?(?:reply|answer|caption|reply bubble|bubble)(?: (text|color|background|background color))? (?:to )?(red|green|blue|black|white|yellow|purple)$/u)
    ?? s.match(/^change the (background|color) of (?:the|your) (?:reply|answer|caption|bubble) to (red|green|blue|black|white|yellow|purple)$/u);
  const m=zh??en;
  if(m && tones[m[2]]) return { type:/背景|底色|background/u.test(m[1]??'')?'paper':'ink', value:tones[m[2]] };
  const size=s.match(/^(?:把|让|将|將)?(?:你(?:的)?|nexa ?|刚才的|这条)?(?:回复|回答|回覆|气泡|提示文字|回复气泡)(?:的)?(?:字号|字体|文字|字)?(?:调|变|再|调得)?(放大|缩小|大|小|还原|正常)(?:一点|一些|点|一号|很多)?$/u)
    ?? s.match(/^(?:make|set) (?:the |your )?(?:reply|answer|caption|bubble)(?: (?:text|font))? (?:much |way |a bit )?(bigger|larger|smaller|normal)$/u);
  if(size) return {type:'size',value:/大|bigger|larger/u.test(size[1])?'large':/小|smaller/u.test(size[1])?'small':undefined};
}

// Paired, high-contrast inks are chosen locally. The webview never accepts
// URLs, markup, custom properties, or arbitrary color strings from a model.
const lightPaper:Record<Ink,string> = {
  red:'#ffe3e1', green:'#53e48c', blue:'#bce3ff', black:'#15181e', white:'#fff',
  purple:'#e8d9ff',yellow:'#ffe171',
};
const darkInk:Record<Ink,string> = {
  red:'#800c22', green:'#004c2e', blue:'#053674', black:'#11151a', white:'#fff',
  purple:'#47137c',yellow:'#564400',
};
const brightInk:Record<Ink,string> = {
  red:'#ff7282',green:'#76f5ae',blue:'#83cfff',black:'#11151a',white:'#fff',
  purple:'#dfb5ff',yellow:'#ffe171',
};

export function replyLookStyle(look?: ReplyLook) {
  if (!look) return;
  const {paper,ink,size}=look;
  const dark=paper==='black'||(!paper && (ink==='white'||ink==='red'||ink==='yellow'));
  const painted=paper || ink;
  const background=paper ? lightPaper[paper] : painted ? (dark?'#101218':'#fcfdff') : undefined;
  const color=ink?(dark?brightInk:darkInk)[ink]:painted?(dark?'#f9fbff':'#11151a'):undefined;
  return {background,color,fontSize:size==='large'?23:size==='small'?13:undefined,WebkitLineClamp:size==='large'?7:5};
}

export function adjustLook(previous: ReplyLook, edit: OverlayEdit): ReplyLook {
  if(edit.type==='reset'||edit.type==='clear')return {};
  const next={...previous,[edit.type]:edit.value};
  if(edit.type==='ink' && (next.ink==='white' || (next.ink==='black' && next.paper==='black') || next.ink===next.paper)) {
    next.paper=next.ink==='white'?'black':undefined;
  }
  if(edit.type==='paper' && (next.ink===next.paper || (next.ink==='white' && next.paper!=='black'))) next.ink=undefined;
  return next;
}
