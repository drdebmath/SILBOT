(function (SILBOT) {
  const { SPHERE_RADIUS, CHANNEL_COLORS, BLOCK } = SILBOT.Config;
  const { key, gridToWorld } = SILBOT.Lattice;

  class Simulator {
    constructor({ scene, cavityMap }) {
      this.scene = scene;
      this.cavityMap = cavityMap;
      this.agents = [];
      this.occupancyMap = new Map();
      this.wallMap = new Set();
      this.targetedNodes = new Set(); // Tracks where moving agents are heading
      this.funnels = [];
      this.funnelMeshes = []; 
      this.isAutoFilling = false;
      this.spawnTimer = 0;
      this.solidifiedCount = 0;
      this.speedMultiplier = 1.0; 
      this.simulationComplete = false; 
      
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
          // Trigger hydraulic chain push
          if (occupant.isIdle()) {
              this.tryPushAgent(occupant, new Set());
          }
      } else {
          // Node completely empty, spawn instantly
          this.createAgentAt(funnelNode.x, spawnY, funnelNode.z);
      }
    }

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

    tryPushAgent(agent, visited) {
        if (!agent.isIdle()) return 'TRAFFIC'; 
        if (visited.has(agent)) return 'TRAPPED'; 

        visited.add(agent);

        const DOWN = [[0,-1,0],[0,-1,1],[0,-1,-1],[1,-1,0],[-1,-1,0]];
        const SIDE = [[1,0,0],[-1,0,0],[0,0,1],[0,0,-1]];
        const UP   = [[0,1,0],[0,1,1],[0,1,-1],[1,1,0],[-1,1,0]];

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

        const processPass = (moves, requiresEmpty) => {
            for (const m of moves) {
                if (requiresEmpty) {
                    if (!m.occupant && !this.targetedNodes.has(m.key)) {
                        agent.beginExpansion(m.x, m.y, m.z);
                        return 'SUCCESS';
                    }
                } else {
                    if (m.occupant && m.occupant.isIdle()) {
                        const res = this.tryPushAgent(m.occupant, visited);
                        if (res === 'SUCCESS') {
                            agent.beginExpansion(m.x, m.y, m.z);
                            return 'SUCCESS';
                        }
                    }
                }
            }
            return null;
        };

        let res;
        
        if ((res = processPass(getMoves(DOWN), true))) return res;
        if ((res = processPass(getMoves(SIDE), true))) return res;
        
        if ((res = processPass(getMoves(DOWN), false))) return res;
        if ((res = processPass(getMoves(SIDE), false))) return res;
        
        if ((res = processPass(getMoves(UP), true))) return res;
        if ((res = processPass(getMoves(UP), false))) return res;

        return 'TRAPPED';
    }

    checkTrapped(agent, visited) {
        if (!agent.isIdle()) return 'TRAFFIC';
        if (visited.has(agent)) return 'TRAPPED';

        visited.add(agent);

        // CRITICAL FIX: The radar must scan ALL 14 directions, including UP. 
        // This prevents particles from prematurely freezing and sealing off upward-curving pockets.
        const ALL_DIRS = [
            [0,-1,0], [0,-1,1], [0,-1,-1], [1,-1,0], [-1,-1,0], // DOWN
            [1,0,0], [-1,0,0], [0,0,1], [0,0,-1],               // SIDE
            [0,1,0], [0,1,1], [0,1,-1], [1,1,0], [-1,1,0]       // UP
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
            } else {
                const res = this.checkTrapped(occupant, visited);
                if (res === 'SUCCESS') return 'SUCCESS';
                if (res === 'TRAFFIC') hitTraffic = true;
            }
        }

        return hitTraffic ? 'TRAFFIC' : 'TRAPPED';
    }

    shouldSolidify(agent) {
        if (agent.y >= BLOCK.height - 2) return false;
        if (!agent.isIdle()) return false;

        const state = this.checkTrapped(agent, new Set());
        return state === 'TRAPPED';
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

    forceSolidifyAll() {
        this.logger("Cavity filled! Forcing remaining surface particles to solidify.");
        [...this.agents].forEach((a) => {
            this.makeSolid(a);
        });
        
        this.isAutoFilling = false; 
        this.simulationComplete = true; 
    }
     
    update(deltaTime) {
      const scaledDeltaTime = deltaTime * this.speedMultiplier;

      this.targetedNodes.clear();
      for (const a of this.agents) {
          if (!a.isIdle()) {
              this.targetedNodes.add(key(a.targetX, a.targetY, a.targetZ));
          }
      }
      
      if (this.isAutoFilling && this.funnels.length > 0 && !this.simulationComplete) {
          this.spawnTimer += scaledDeltaTime;
          if (this.spawnTimer >= 0.2) { 
            this.spawnTimer = 0;
            this.funnels.forEach(f => this.injectParticle(f));
          }
      }

      [...this.agents].forEach((a) => a.update(scaledDeltaTime));

      [...this.agents].forEach((a) => {
          if (this.shouldSolidify(a)) {
              this.makeSolid(a);
          }
      });

      if (this.isAutoFilling && !this.simulationComplete) {
          if (this.checkIfSimulationComplete()) {
              this.forceSolidifyAll();
          }
      }
    }
  }

  SILBOT.Simulator = Simulator;
})(window.SILBOT);