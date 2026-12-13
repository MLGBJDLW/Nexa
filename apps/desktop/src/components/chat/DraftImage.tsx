import { useEffect, useState, type ImgHTMLAttributes } from "react";
import type { DraftAttachment } from "../../lib/draftAttachments";
import { ImagePreview } from "../ui/ImagePreview";

export function DraftImage({ attachment, zoomable, ...props }: ImgHTMLAttributes<HTMLImageElement> & { attachment: DraftAttachment; zoomable?: boolean }) {
  const [preview, setPreview] = useState<{ attachment: DraftAttachment; url: string }>();
  useEffect(() => {
    let active = true;
    let url: string | undefined;
    void attachment.read().then(blob => {
      if (!active) return;
      url = URL.createObjectURL(blob);
      setPreview({ attachment, url });
    }).catch(() => {});
    return () => {
      active = false;
      if (url) URL.revokeObjectURL(url);
    };
  }, [attachment]);
  const src = preview?.attachment === attachment ? preview.url : undefined;
  return zoomable && src ? <ImagePreview {...props} src={src} /> : <img {...props} src={src} />;
}
