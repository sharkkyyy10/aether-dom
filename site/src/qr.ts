import qrcode from "qrcode-generator";

/** A QR code as an image address: dark on white, because that is what cameras read best. */
export function qr(text: string): string {
  const code = qrcode(0, "M");
  code.addData(text);
  code.make();
  return code.createDataURL(8, 32);
}
