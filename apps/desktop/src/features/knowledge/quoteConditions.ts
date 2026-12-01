// A quote's stated currency applies across pages. Tax, equipment and cancellation
// clauses are checked only against an adjacent line in the same evidence block.
const currencyNames: Record<string, string> = {
  'us dollars': 'USD', 'us dollar': 'USD', 美元: 'USD',
  'canadian dollars': 'CAD', 'canadian dollar': 'CAD', 加元: 'CAD', 加币: 'CAD', 加幣: 'CAD',
  'australian dollars': 'AUD', 澳元: 'AUD', 港元: 'HKD', 港币: 'HKD', 港幣: 'HKD',
  euros: 'EUR', euro: 'EUR', 欧元: 'EUR', 歐元: 'EUR', 人民币: 'CNY', 人民幣: 'CNY',
  日元: 'JPY', 日圓: 'JPY', 英镑: 'GBP', 英鎊: 'GBP',
};
const currencyApi = Intl as typeof Intl & { supportedValuesOf?: (key: 'currency') => string[] };
const currencyCodes = new Set(currencyApi.supportedValuesOf?.('currency') ??
  'USD CAD AUD NZD HKD SGD TWD EUR GBP CNY JPY CHF INR KRW MXN BRL ZAR'.split(' '));
export const knownCurrency = (unit: string) => currencyCodes.has(unit.toUpperCase());

export interface CurrencyDeclaration {
  unit: string | null;
  global: boolean;
}
export function quoteCurrency(line: string): CurrencyDeclaration | null {
  const text = line.normalize('NFKC').trim().toLowerCase();
  const declaration = text.match(
    /^(?:(?:(?:quote|quotation|settlement|pricing|document)\s+)?currency|(?:本报价|本報價|结算|結算|报价|報價|计价|計價)?[币幣][种種])\s*[:=]\s*(.+)$/u,
  ) ?? text.match(
    /^(?:all (?:prices|amounts) (?:are )?(?:quoted |stated |expressed )?in\s+|(?:本报价|本報價|所有金额|所有金額|所有价格|所有價格|全部金额|全部金額)(?:均|皆)?(?:以|按|使用))(.+)$/u,
  );
  if (!declaration) return null;
  const value = declaration[1].trim();
  const first = value.split(/[;；。]/u)[0].trim().replace(/[.]$/, '');
  const unit = knownCurrency(first) ? first.toUpperCase() : currencyNames[first];
  // A stated but unreadable, unknown or multi-currency declaration is evidence
  // of uncertainty. Dropping it would silently restore the default for "$".
  const otherCodes = line.match(/\b[A-Z]{3}\b/g) ?? [];
  const uncertain = !unit || otherCodes.some((code) => knownCurrency(code) && code !== unit);
  const global = !/^(?:currency|[币幣][种種])\s*[:=]/u.test(text)
    || /all (?:prices|amounts)|所有(?:金[额額]|[价價]格)|全部金[额額]/u.test(text);
  return { unit: uncertain ? null : unit, global };
}

type Basis = 'gross' | 'net' | 'equipment' | 'cancellation';
export function quoteBasis(kind: string, name: string): Basis | null {
  if (kind === 'amount') {
    if (/未[税稅]|不含[税稅]|[税稅]前|pre[- ]?tax|before tax|net (?:total|price|amount)|excl(?:uding)?\.? (?:tax|vat)/iu.test(name)) return 'net';
    if (/含[税稅]|[价價][税稅]合[计計]|[税稅][后後]|gross (?:total|price|amount)|(?:tax|vat)[ -]incl|incl(?:uding)?\.? (?:tax|vat)/iu.test(name)) return 'gross';
  }
  if (kind === 'boolean') {
    if (/设备|設備|器材|equipment|gear/iu.test(name) && /含|全免|免[费費]|includ|inclusive|waiv|free|complimentary/iu.test(name)) return 'equipment';
    if (/取消|退[订訂]|cancel/iu.test(name) && /免[费費]|随时|隨時|[无無][条條]件|free|refundab/iu.test(name)) return 'cancellation';
  }
  return null;
}

export function conflictingClause(basis: Basis, value: string, neighbor: string): boolean {
  const text = neighbor.normalize('NFKC').trim().toLowerCase();
  if (basis === 'gross' || basis === 'net') {
    // A separate priced subtotal is a different field, not a qualification.
    if (!/^(?:(?:sales )?tax|vat|税费|稅費|税务|稅務|税金|稅金|税|稅|口径|口徑|计税方式|計稅方式|税务说明|稅務說明|(?:all prices|此报价|此報價|本报价|本報價))(?=[:\s=]|另|未|不|已|均|为|為|含|不含)/u.test(text)) return false;
    const excludes = /exclud|excl(?:\.|usive of)|not included|before tax|pre[- ]?tax|plus (?:tax|vat)|added on|(?:未[含計计]?|不含)(?:增值|銷售|销售)?[税稅]|[税稅]前|另(?:行)?[加計计收]|[税稅]外加/u.test(text);
    return basis === 'gross' ? excludes : !excludes && /includ|incl\.|含[税稅]|[税稅]後|[税稅]后/u.test(text);
  }
  if (basis === 'cancellation') {
    if (!/cancel|退[订訂]|取消/u.test(text)) return false;
    return /only (?:if|up to|until|before|within)|up to \d|(?:at least|within|before|after|prior to|subject to|thereafter|non[- ]refundable)|\d+\s*(?:days?|hours?)|仅|僅|提前|以内|以內|逾期|违约金|違約金/u.test(text);
  }
  if (value !== 'true' || !/equipment|projector|audio|gear|设备|設備|器材|音[响響]|投影/u.test(text)) return false;
  return text.split(/[;；。]|(?:\bbut\b|但[是]?)/u).some((clause) => {
    if (/no (?:separate|additional|extra) (?:charge|fee|rental)|(?:无[需须須]|無[需须須]|不必|不[用需])另/u.test(clause)) return false;
    return /(?:separate|additional|extra|mandatory) (?:audio |equipment )?(?:rental|charge|fee|cost).*(?:payable|required|applies)|charged separately|not included|at (?:an? )?(?:extra|additional) (?:cost|charge)|另(?:行|外)?[收付計计租]|[需須须]付[费費]|不包[含括]/u.test(clause);
  });
}
