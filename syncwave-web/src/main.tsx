import React from 'react';
import { createRoot } from 'react-dom/client';
import { HashRouter, Route, Routes } from 'react-router-dom';
import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { DesktopShell } from './app/desktop-shell';
import { AuthGate } from './features/auth/auth-gate';

const client = new QueryClient({ defaultOptions: { queries: {
  retry: false, refetchOnWindowFocus: false, refetchOnReconnect: false,
} } });
createRoot(document.getElementById('root')!).render(
  <React.StrictMode><QueryClientProvider client={client}><HashRouter>
    <Routes><Route path="*" element={<AuthGate render={user => <DesktopShell user={user} />} />} /></Routes>
  </HashRouter></QueryClientProvider></React.StrictMode>,
);
