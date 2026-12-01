import { useEffect, useState, type ImgHTMLAttributes } from "react";
import type { DraftAttachment } from "../../lib/draftAttachments";

export function DraftImage({ attachment, ...props }: ImgHTMLAttributes<HTMLImageElement> & { attachment: DraftAttachment }) {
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
  return <img {...props} src={preview?.attachment === attachment ? preview.url : undefined} />;
}
