(function (SILBOT) {
  const { SPHERE_RADIUS, CHANNEL_COLORS, BLOCK } = SILBOT.Config;
  const { key, gridToWorld } = SILBOT.Lattice;

  // How often (seconds) we look for a particle that has quietly run out of room,
  // even if no push chain ever touched it this frame.
  const TRAPPED_SCAN_INTERVAL = 0.35;

  // How often (seconds) we pop one particle off the "finishing" queue at the end
  // of the fill. This is what stops the whole cavity turning grey in one frame.
  const SOLIDIFY_QUEUE_INTERVAL = 0.08;

  class Simulator {
    constructor({ scene, cavityMap }) {
      this.scene = scene;
      this.cavityMap = cavityMap;
      this.agents = [];
      this.occupancyMap = new Map();
      this.wallMap = new Set();
      this.targetedNodes = new Set();
      this.funnels = [];
      this.funnelMeshes = [];
      this.isAutoFilling = false;
      this.spawnTimer = 0;
      this.solidifiedCount = 0;
      this.speedMultiplier = 1.0;
      this.simulationComplete = false;

      // --- bookkeeping for "solidify one particle at a time" ---
      this.trappedScanTimer = 0;
      this.solidifyQueue = [];
      this.solidifyQueueTimer = 0;
      this.isFinishing = false;

      this.logger = () => {};
      this.sphereGeo = new THREE.SphereGeometry(SPHERE_RADIUS, 16, 16);
      this.funnelGeo = new THREE.ConeGeometry(0.8, 1.5, 16);
      this.funnelGeo.rotateX(Math.PI);
      this.funnelMat = new THREE.MeshStandardMaterial({ color: 0x333333, metalness: 0.8 });
    }

    setLogger(loggerFunc) { this.logger = loggerFunc; }

    placeFunnelAtNode(node) {
      if (this.funnels.some(f => f.x === node.x && f.z === node.z)) return;
      this.funnels.push(node);
      const funnelMesh = new THREE.Mesh(this.funnelGeo, this.funnelMat);
      const funnelPos = gridToWorld(node.x, node.y, node.z);
      funnelMesh.position.set(funnelPos.x, funnelPos.y + 1.8, funnelPos.z);
      this.scene.add(funnelMesh);
      this.funnelMeshes.push(funnelMesh);
      this.logger(`Funnel placed at Grid(${node.x}, ${node.y}, ${node.z})`);
    }

    removeFunnels() {
      this.funnelMeshes.forEach(mesh => this.scene.remove(mesh));
      this.funnelMeshes = [];
      this.funnels = [];
      this.logger("All funnels removed.");
    }

    toggleAutoFill(state) {
      this.isAutoFilling = state;
      if (state) this.simulationComplete = false;
    }

    createAgentAt(x, y, z) {
      const agentKey = key(x, y, z);
      const color = CHANNEL_COLORS[Math.floor(Math.random() * CHANNEL_COLORS.length)];
      const agent = new SILBOT.Agent({ x, y, z, color, sphereGeo: this.sphereGeo, scene: this.scene, simulator: this });
      this.occupancyMap.set(agentKey, agent);
      this.agents.push(agent);
      return agent;
    }

    injectParticle(funnelNode) {
      const spawnY = funnelNode.y + 1;
      const spawnKey = key(funnelNode.x, spawnY, funnelNode.z);

      if (this.wallMap.has(spawnKey) || this.targetedNodes.has(spawnKey)) return;

      const occupant = this.occupancyMap.get(spawnKey);

      if (occupant) {
          if (occupant.isIdle()) {
              // The funnel acts as the initial "Push".
              const res = this.tryPushAgent(occupant, new Set());
              if (res === 'TRAPPED' && occupant.y < BLOCK.height - 2) {
                  this.makeSolid(occupant);
              }
          }
      } else {
          this.createAgentAt(funnelNode.x, spawnY, funnelNode.z);
      }
    }

    // The ONLY place a particle actually turns into a solid grey wall piece.
    makeSolid(agent) {
      agent.solidify();
      const agentKey = key(agent.x, agent.y, agent.z);

      this.cavityMap.delete(agentKey);
      this.wallMap.add(agentKey);
      this.occupancyMap.delete(agentKey);

      this.agents = this.agents.filter(a => a !== agent);
      this.solidifiedCount++;

      if (this.solidifiedCount % 10 === 0) {
          this.logger(`Milestone: ${this.solidifiedCount} particles packed into the cavity.`);
      }
    }

    // Recursive "push" used when a funnel injects a particle. If the whole chain of idle
    // particles it tries to push through is genuinely blocked, exactly ONE particle (the
    // deepest one that has nowhere left to go) is frozen, then we ABORT so nothing else
    // freezes in the same call.
    tryPushAgent(agent, visited) {
        if (!agent.isIdle()) return 'TRAFFIC';
        if (visited.has(agent)) return 'TRAPPED';

        visited.add(agent);

        // Movement strictly restricted to same and lower layers
        const DOWN = [[0,-1,0],[0,-1,1],[0,-1,-1],[1,-1,0],[-1,-1,0]];
        const SIDE = [[1,0,0],[-1,0,0],[0,0,1],[0,0,-1]];

        const getMoves = (dirs) => {
            let moves = [];
            for (const [dx, dy, dz] of dirs) {
                const nx = agent.x + dx, ny = agent.y + dy, nz = agent.z + dz;
                const nKey = key(nx, ny, nz);
                if (!this.cavityMap.has(nKey) || this.wallMap.has(nKey)) continue;
                moves.push({ x: nx, y: ny, z: nz, key: nKey, occupant: this.occupancyMap.get(nKey) });
            }
            return moves.sort(() => Math.random() - 0.5);
        };

        const orderedMoves = [...getMoves(DOWN), ...getMoves(SIDE)];
        let hitTraffic = false;

        for (const m of orderedMoves) {
            if (!m.occupant) {
                if (!this.targetedNodes.has(m.key)) {
                    agent.beginExpansion(m.x, m.y, m.z);
                    return 'SUCCESS';
                } else {
                    hitTraffic = true;
                    continue;
                }
            }

            if (!m.occupant.isIdle()) {
                hitTraffic = true;
                continue;
            }

            if (visited.has(m.occupant)) {
                hitTraffic = true;
                continue;
            }

            // PUSH!
            const res = this.tryPushAgent(m.occupant, visited);

            if (res === 'SUCCESS') {
                agent.beginExpansion(m.x, m.y, m.z);
                return 'SUCCESS';
            } else if (res === 'TRAFFIC') {
                hitTraffic = true;
            } else if (res === 'TRAPPED') {
                // The particle we just pushed genuinely has nowhere left to go. Freeze it,
                // and it alone, then back off for this frame so nothing else in the chain
                // freezes alongside it.
                if (m.occupant.y < BLOCK.height - 2) {
                    this.makeSolid(m.occupant);
                    return 'ABORT';
                } else {
                    hitTraffic = true;
                }
            } else if (res === 'ABORT') {
                return 'ABORT';
            }
        }

        return hitTraffic ? 'TRAFFIC' : 'TRAPPED';
    }

    // Thorough "is there truly no space anywhere on my layer or below" check. Unlike
    // tryPushAgent, this never moves or freezes anything itself - it just answers the
    // question, so callers can decide what to do with a single particle at a time.
    checkTrapped(agent, visited) {
        if (!agent.isIdle()) return 'TRAFFIC';
        if (visited.has(agent)) return 'CYCLE';

        visited.add(agent);

        const ALL_DIRS = [
            [0,-1,0], [0,-1,1], [0,-1,-1], [1,-1,0], [-1,-1,0],
            [1,0,0], [-1,0,0], [0,0,1], [0,0,-1]
        ];

        let hitTraffic = false;

        for (const [dx, dy, dz] of ALL_DIRS) {
            const nx = agent.x + dx, ny = agent.y + dy, nz = agent.z + dz;
            const nKey = key(nx, ny, nz);

            if (!this.cavityMap.has(nKey) || this.wallMap.has(nKey)) continue;

            const occupant = this.occupancyMap.get(nKey);
            if (!occupant) return 'SUCCESS';

            if (!occupant.isIdle()) {
                hitTraffic = true;
                continue;
            }

            if (visited.has(occupant)) continue;

            const res = this.checkTrapped(occupant, visited);
            if (res === 'SUCCESS') return 'SUCCESS';
            if (res === 'TRAFFIC') hitTraffic = true;
        }

        return hitTraffic ? 'TRAFFIC' : 'TRAPPED';
    }

    // Looks across ALL idle particles (not just ones a push chain happened to touch) for
    // one that has quietly become boxed in. Freezes at most ONE per call — this is what
    // guarantees particles never appear to solidify "together" during normal filling.
    scanForStrandedAgent() {
      for (const agent of this.agents) {
        if (!agent.isIdle()) continue;
        if (agent.y >= BLOCK.height - 2) continue; // keep the top open while still actively filling

        const result = this.checkTrapped(agent, new Set());
        if (result === 'TRAPPED') {
          this.makeSolid(agent);
          return true;
        }
      }
      return false;
    }

    checkIfSimulationComplete() {
        if (this.agents.length === 0) return false;
        if (this.agents.some(a => !a.isIdle())) return false;

        let funnelsBlocked = true;
        for (const f of this.funnels) {
            const spawnY = f.y + 1;
            const spawnKey = key(f.x, spawnY, f.z);

            if (!this.wallMap.has(spawnKey) && !this.occupancyMap.has(spawnKey)) {
                funnelsBlocked = false;
                break;
            }

            const occupant = this.occupancyMap.get(spawnKey);
            if (occupant) {
                if (this.checkTrapped(occupant, new Set()) === 'SUCCESS') {
                    funnelsBlocked = false;
                    break;
                }
            }
        }

        return funnelsBlocked;
    }

    // Instead of instantly turning every remaining particle into a wall in one loop (which
    // is what made the whole cavity flash grey at once), we queue the stragglers up and
    // solidify one every SOLIDIFY_QUEUE_INTERVAL seconds via processSolidifyQueue().
    forceSolidifyAll() {
        if (this.isFinishing) return;
        this.isFinishing = true;
        this.isAutoFilling = false;
        this.solidifyQueue = [...this.agents];
        this.solidifyQueueTimer = 0;
        this.logger("Cavity filled! Settling the last stranded particles one by one...");
    }

    processSolidifyQueue(deltaTime) {
        if (this.solidifyQueue.length === 0) {
            if (this.isFinishing) {
                this.isFinishing = false;
                this.simulationComplete = true;
                this.logger("All particles solidified. Structure complete.");
            }
            return;
        }

        this.solidifyQueueTimer += deltaTime;
        if (this.solidifyQueueTimer >= SOLIDIFY_QUEUE_INTERVAL) {
            this.solidifyQueueTimer = 0;
            const next = this.solidifyQueue.shift();
            if (next && this.agents.includes(next)) {
                this.makeSolid(next);
            }
        }
    }

    update(deltaTime) {
      const scaledDeltaTime = deltaTime * this.speedMultiplier;

      this.targetedNodes.clear();
      for (const a of this.agents) {
          if (!a.isIdle()) {
              this.targetedNodes.add(key(a.targetX, a.targetY, a.targetZ));
          }
      }

      // The funnel injection is the only thing that actively pushes particles around.
      if (this.isAutoFilling && this.funnels.length > 0 && !this.simulationComplete) {
          this.spawnTimer += scaledDeltaTime;
          if (this.spawnTimer >= 0.2) {
            this.spawnTimer = 0;
            this.funnels.forEach(f => this.injectParticle(f));
          }
      }

      [...this.agents].forEach((a) => a.update(scaledDeltaTime));

      // Individually freeze any particle that has genuinely run out of room, throttled so
      // it never reads as a batch/simultaneous event.
      if (!this.isFinishing) {
          this.trappedScanTimer += scaledDeltaTime;
          if (this.trappedScanTimer >= TRAPPED_SCAN_INTERVAL) {
              this.trappedScanTimer = 0;
              this.scanForStrandedAgent();
          }
      }

      // Drain any queued end-of-fill particles one at a time.
      this.processSolidifyQueue(scaledDeltaTime);

      if (this.isAutoFilling && !this.simulationComplete && !this.isFinishing) {
          if (this.checkIfSimulationComplete()) {
              this.forceSolidifyAll();
          }
      }
    }
  }

  SILBOT.Simulator = Simulator;
})(window.SILBOT);