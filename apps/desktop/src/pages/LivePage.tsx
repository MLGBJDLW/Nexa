import { Navigate, useLocation, useNavigate } from 'react-router';
import { LiveWorkspace } from '../features/live/LiveWorkspace';
import { desktopLiveTransport } from '../features/live/desktopLiveTransport';
export function LivePage() {
  const navigate = useNavigate();
  const location = useLocation();
  if (location.pathname === '/live' && location.state?.duplex) {
    return <Navigate to="/chat" replace state={{ duplex: location.state.duplex }} />;
  }
  return <LiveWorkspace transport={desktopLiveTransport} background={location.pathname !== '/live'}
    onReturn={() => navigate('/live')} onSendToChat={initialMessage => navigate('/chat', { state: { initialMessage } })} />;
}
