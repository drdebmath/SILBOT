(function (SILBOT) {
  function setup(simulator, camera, stats) {
    const btnAutoFill = document.getElementById('btn-autofill');
    const btnPutFunnel = document.getElementById('btn-put-funnel');
    const btnRemoveFunnel = document.getElementById('btn-remove-funnel');
    const btnTheme = document.getElementById('btn-theme'); // Theme Toggle
    const eventLog = document.getElementById('event-log');
    
    const raycaster = new THREE.Raycaster();
    const mouse = new THREE.Vector2();
    let isAutoFilling = false;
    let isDarkMode = false;

    // --- LOGGING SYSTEM ---
    function logMessage(message) {
      const time = new Date().toLocaleTimeString('en-US', { hour12: false });
      const div = document.createElement('div');
      div.className = 'log-entry';
      div.innerHTML = `<span class="log-time">[${time}]</span> ${message}`;
      eventLog.appendChild(div);
      eventLog.scrollTop = eventLog.scrollHeight;
    }

    simulator.setLogger(logMessage);
    logMessage("System initialized. Awaiting input...");

    // --- DARK MODE TOGGLE ---
    btnTheme.addEventListener('click', () => {
      isDarkMode = !isDarkMode;
      document.body.classList.toggle('dark-mode', isDarkMode);
      btnTheme.innerText = isDarkMode ? "☀️ Light" : "🌙 Dark";
      
      // Update Scene Background color slightly to match theme if desired
      if (simulator.scene) {
          const bgHex = isDarkMode ? 0x0f172a : SILBOT.Config.BACKGROUND;
          simulator.scene.background.setHex(bgHex);
          simulator.scene.fog.color.setHex(bgHex);
      }
    });

    // --- RAYCASTER (Mouse Clicks) ---
    window.addEventListener('pointerdown', (event) => {
      // Prevent raycasting if clicking on the UI panel
      if (isAutoFilling || event.target.closest('#ui-overlay')) return;
      
      // On desktop, require Shift. On Mobile, we allow direct tap if "Put Funnel" mode is needed.
      const isMobile = window.innerWidth <= 768;
      if (!isMobile && !event.shiftKey) return; 

      mouse.x = (event.clientX / window.innerWidth) * 2 - 1;
      mouse.y = -(event.clientY / window.innerHeight) * 2 + 1;
      raycaster.setFromCamera(mouse, camera);
      
      const intersects = raycaster.intersectObject(simulator.structureMesh);
      if (intersects.length > 0) {
        const instanceId = intersects[0].instanceId;
        if (instanceId !== undefined) {
          const clickedNode = simulator.structureMesh.userData.nodes[instanceId];
          if (clickedNode && clickedNode.y >= SILBOT.Config.BLOCK.height - 2) {
             simulator.placeFunnelAtNode(clickedNode);
             btnAutoFill.disabled = false;
             btnAutoFill.style.backgroundColor = "#10b981"; 
          }
        }
      }
    });

    // --- BUTTON CONTROLS ---
    btnPutFunnel.addEventListener('click', () => {
        if (isAutoFilling) return;
        const msg = window.innerWidth <= 768 
            ? "ACTION: Tap the purple nodes at the top of the cavity to place a funnel."
            : "ACTION: Hold SHIFT and click on the purple nodes at the top to place a funnel.";
        logMessage(msg);
    });

    btnRemoveFunnel.addEventListener('click', () => {
        simulator.removeFunnels();
        if (isAutoFilling) {
            isAutoFilling = false;
            simulator.toggleAutoFill(isAutoFilling);
            logMessage("Auto-fill stopped.");
            btnAutoFill.innerText = "Start Auto-Fill";
        }
        btnAutoFill.disabled = true;
        btnAutoFill.style.backgroundColor = "";
    });

    btnAutoFill.addEventListener('click', () => {
      isAutoFilling = !isAutoFilling;
      simulator.toggleAutoFill(isAutoFilling);
      
      if (isAutoFilling) {
        logMessage("Auto-fill started. Injecting particles...");
        btnAutoFill.innerText = "Stop Auto-Fill";
        btnAutoFill.style.backgroundColor = "#ef4444";
      } else {
        logMessage("Auto-fill stopped.");
        btnAutoFill.innerText = "Start Auto-Fill";
        btnAutoFill.style.backgroundColor = "#10b981";
      }
    });

    // --- STATS REFRESH ---
    function refresh() {
      stats.stepEl.innerText = simulator.solidifiedCount;
      stats.countEl.innerText = simulator.agents.length;
    }

    return { refresh };
  }

  SILBOT.UI = { setup };
})(window.SILBOT);