import { useLocation, useNavigate } from 'react-router';
import { LiveWorkspace } from '../features/live/LiveWorkspace';
import { desktopLiveTransport } from '../features/live/desktopLiveTransport';
export function LivePage() {
  const navigate = useNavigate();
  const location = useLocation();
  return <LiveWorkspace transport={desktopLiveTransport} background={location.pathname !== '/live'}
    requestedDuplex={location.pathname === '/live' ? location.state?.duplex : undefined}
    onConfigureDuplex={protocol => navigate(`/settings?tab=providers&duplex=${protocol}`)}
    onReturn={() => navigate('/live')} onSendToChat={initialMessage => navigate('/chat', { state: { initialMessage } })} />;
}
