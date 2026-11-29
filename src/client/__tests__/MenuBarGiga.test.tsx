import React from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { MenuBarGiga } from '../components/MenuBarGiga';
import { loadRouterState } from '../lib/routerClient';

describe('MenuBarGiga layout switcher and interactive popover', () => {
  beforeEach(() => {
    window.localStorage.clear();
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new Error('offline')));
  });

  it('switches between Compact (Idle/Active) and Classic layouts and persists selection', async () => {
    const state = await loadRouterState();
    render(
      <MenuBarGiga
        state={state}
        busy={false}
        onRefresh={vi.fn()}
        onKillWorker={vi.fn()}
        onAdjustProviderRpm={vi.fn()}
      />
    );

    const classicBtn = screen.getByRole('button', { name: 'Classic' });
    fireEvent.click(classicBtn);
    expect(window.localStorage.getItem('lingonberry.menubar.layout')).toBe('classic');

    const compactBtn = screen.getByRole('button', { name: 'Compact (Idle/Active)' });
    fireEvent.click(compactBtn);
    expect(window.localStorage.getItem('lingonberry.menubar.layout')).toBe('compact');
  });
});
